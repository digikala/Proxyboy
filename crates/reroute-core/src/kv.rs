//! The key-value store scripts share: `reroute.store` in a script, the Store panel in
//! the UIs, `store.json` on disk.
//!
//! Every operation takes the one lock, so a read-modify-write such as [`KvStore::update`]
//! or [`KvStore::increment`] cannot lose a write made by another request in between.
//! Values are JSON. A value can carry a time to live: once that passes it reads as absent
//! and [`KvStore::sweep`] drops it. The store counts its changes on a watch channel so a
//! panel can follow it and whoever saves it knows when to.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

/// How many keys the store holds at most.
pub const MAX_KEYS: usize = 10_000;
/// The longest serialized value, in bytes.
pub const MAX_VALUE_BYTES: usize = 256 * 1024;
/// What all keys and values together may take, in bytes.
pub const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
/// The longest key, in bytes.
pub const MAX_KEY_BYTES: usize = 256;

/// Why a write was refused. The messages are written for a script's console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KvError {
    /// Empty or longer than [`MAX_KEY_BYTES`].
    InvalidKey(String),
    TooManyKeys,
    ValueTooLarge {
        key: String,
        bytes: usize,
    },
    StoreFull,
    /// `increment` on a value that is not a number, or one that would not be finite.
    NotANumber(String),
}

impl fmt::Display for KvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KvError::InvalidKey(key) if key.is_empty() => {
                write!(f, "A store key cannot be empty")
            }
            KvError::InvalidKey(key) => write!(
                f,
                "The store key {key:?} is too long: a key is at most {MAX_KEY_BYTES} bytes"
            ),
            KvError::TooManyKeys => write!(f, "The store holds {MAX_KEYS} keys already"),
            KvError::ValueTooLarge { key, bytes } => write!(
                f,
                "The value of {key:?} is {bytes} bytes; the store keeps at most {} KB per key",
                MAX_VALUE_BYTES / 1024
            ),
            KvError::StoreFull => write!(
                f,
                "The store is full: it keeps at most {} MB in all",
                MAX_TOTAL_BYTES / 1024 / 1024
            ),
            KvError::NotANumber(key) => write!(f, "The value of {key:?} is not a number"),
        }
    }
}

impl std::error::Error for KvError {}

/// One key with its value, as the panels list it and as `store.json` keeps it.
/// Times are milliseconds since the Unix epoch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvEntry {
    pub key: String,
    pub value: Value,
    pub updated: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
}

/// The saved form of the store.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KvSnapshot {
    pub entries: Vec<KvEntry>,
}

struct Stored {
    value: Value,
    /// Serialized length of the value, counted toward [`MAX_TOTAL_BYTES`].
    size: usize,
    updated: u64,
    expires: Option<u64>,
}

impl Stored {
    fn live_at(&self, now: u64) -> bool {
        self.expires.is_none_or(|deadline| deadline > now)
    }

    fn entry(&self, key: &str) -> KvEntry {
        KvEntry {
            key: key.to_owned(),
            value: self.value.clone(),
            updated: self.updated,
            expires: self.expires,
        }
    }
}

#[derive(Default)]
struct Inner {
    entries: BTreeMap<String, Stored>,
    /// Keys and values together, so the total limit is a lookup and not a walk.
    total: usize,
}

impl Inner {
    fn live(&self, key: &str, now: u64) -> Option<&Stored> {
        self.entries.get(key).filter(|stored| stored.live_at(now))
    }

    /// Puts `value` under `key`, checking the limits first so a refused write leaves
    /// the store as it was. `expires` is kept from an earlier entry when `ttl` is `None`.
    fn put(
        &mut self,
        key: &str,
        value: Value,
        ttl: Option<Duration>,
        now: u64,
    ) -> Result<(), KvError> {
        if key.is_empty() || key.len() > MAX_KEY_BYTES {
            return Err(KvError::InvalidKey(key.to_owned()));
        }
        let size = serde_json::to_vec(&value).map_or(0, |bytes| bytes.len());
        if size > MAX_VALUE_BYTES {
            return Err(KvError::ValueTooLarge {
                key: key.to_owned(),
                bytes: size,
            });
        }
        // An expired entry under the same key is replaced, not counted as present.
        let previous = self.entries.get(key);
        let was_live = previous.is_some_and(|stored| stored.live_at(now));
        let previous_size = previous.map_or(0, |stored| key.len() + stored.size);
        if !was_live && self.entries.len() - usize::from(previous.is_some()) >= MAX_KEYS {
            return Err(KvError::TooManyKeys);
        }
        if self.total - previous_size + key.len() + size > MAX_TOTAL_BYTES {
            return Err(KvError::StoreFull);
        }
        let expires = match ttl {
            Some(ttl) => Some(now.saturating_add(ttl.as_millis().min(u128::from(u64::MAX)) as u64)),
            None if was_live => previous.and_then(|stored| stored.expires),
            None => None,
        };
        self.total = self.total - previous_size + key.len() + size;
        self.entries.insert(
            key.to_owned(),
            Stored {
                value,
                size,
                updated: now,
                expires,
            },
        );
        Ok(())
    }

    fn remove(&mut self, key: &str) -> Option<Stored> {
        let stored = self.entries.remove(key)?;
        self.total -= key.len() + stored.size;
        Some(stored)
    }

    /// Drops every expired entry; how many went.
    fn sweep(&mut self, now: u64) -> usize {
        let expired: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, stored)| !stored.live_at(now))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &expired {
            self.remove(key);
        }
        expired.len()
    }
}

pub struct KvStore {
    inner: Mutex<Inner>,
    /// Counts changes, so panels can follow the store and whoever saves it knows when to.
    changed: watch::Sender<u64>,
}

impl Default for KvStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KvStore {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            changed: watch::channel(0).0,
        }
    }

    /// Yields whenever a key is set, deleted or swept, or the store is cleared or
    /// restored. Reads do not count.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // A panic inside `update`'s callback must not take the store down with it.
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn notify(&self) {
        // Unlike `send`, this also counts when nobody is listening yet.
        self.changed.send_modify(|count| *count += 1);
    }

    /// The value under `key`; `None` when absent or expired.
    pub fn get(&self, key: &str) -> Option<Value> {
        let now = now_ms();
        self.lock()
            .live(key, now)
            .map(|stored| stored.value.clone())
    }

    /// Puts `value` under `key`. With a `ttl` the value expires after it; without one it
    /// keeps the deadline an earlier value under the key had.
    pub fn set(&self, key: &str, value: Value, ttl: Option<Duration>) -> Result<(), KvError> {
        self.lock().put(key, value, ttl, now_ms())?;
        self.notify();
        Ok(())
    }

    /// Replaces the value under `key` with what `f` makes of the current one (`None`
    /// when absent or expired), without letting another write in between. Returns the
    /// new value. `f` runs under the store's lock, so it must not use the store itself.
    pub fn update(
        &self,
        key: &str,
        f: impl FnOnce(Option<Value>) -> Value,
    ) -> Result<Value, KvError> {
        self.try_update(key, |current| Ok(f(current)))
    }

    /// [`KvStore::update`] for a function that can fail: when `f` returns an error the
    /// key is left as it was and the error comes back. A script's `update` callback
    /// that throws goes through here.
    pub fn try_update<E: From<KvError>>(
        &self,
        key: &str,
        f: impl FnOnce(Option<Value>) -> Result<Value, E>,
    ) -> Result<Value, E> {
        let now = now_ms();
        let mut inner = self.lock();
        let current = inner.live(key, now).map(|stored| stored.value.clone());
        let next = f(current)?;
        inner.put(key, next.clone(), None, now)?;
        drop(inner);
        self.notify();
        Ok(next)
    }

    /// Adds `by` to the number under `key`, counting an absent key as 0. Returns the new
    /// number. A value that is not a number is left alone and reported.
    pub fn increment(&self, key: &str, by: f64) -> Result<f64, KvError> {
        let now = now_ms();
        let mut inner = self.lock();
        let current = match inner.live(key, now).map(|stored| &stored.value) {
            None => 0.0,
            Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
            Some(_) => return Err(KvError::NotANumber(key.to_owned())),
        };
        let next = current + by;
        if !next.is_finite() {
            return Err(KvError::NotANumber(key.to_owned()));
        }
        inner.put(key, number_value(next), None, now)?;
        drop(inner);
        self.notify();
        Ok(next)
    }

    /// Drops `key`. False when there was nothing live under it.
    pub fn delete(&self, key: &str) -> bool {
        let now = now_ms();
        let removed = self
            .lock()
            .remove(key)
            .is_some_and(|stored| stored.live_at(now));
        if removed {
            self.notify();
        }
        removed
    }

    /// The live keys starting with `prefix`, sorted. An empty prefix lists them all.
    pub fn keys(&self, prefix: &str) -> Vec<String> {
        let now = now_ms();
        self.lock()
            .entries
            .range(prefix.to_owned()..)
            .take_while(|(key, _)| key.starts_with(prefix))
            .filter(|(_, stored)| stored.live_at(now))
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// The live entries whose key starts with `prefix`, sorted by key, for the panels.
    pub fn entries(&self, prefix: &str) -> Vec<KvEntry> {
        let now = now_ms();
        self.lock()
            .entries
            .range(prefix.to_owned()..)
            .take_while(|(key, _)| key.starts_with(prefix))
            .filter(|(_, stored)| stored.live_at(now))
            .map(|(key, stored)| stored.entry(key))
            .collect()
    }

    /// Drops everything.
    pub fn clear(&self) {
        let had_entries = {
            let mut inner = self.lock();
            let had_entries = !inner.entries.is_empty();
            *inner = Inner::default();
            had_entries
        };
        if had_entries {
            self.notify();
        }
    }

    /// How many live keys the store holds.
    pub fn len(&self) -> usize {
        let now = now_ms();
        self.lock()
            .entries
            .values()
            .filter(|stored| stored.live_at(now))
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Drops the expired entries; how many went. Reads already skip them, so this only
    /// frees their room, which the save timer does before each save.
    pub fn sweep(&self) -> usize {
        let dropped = self.lock().sweep(now_ms());
        if dropped > 0 {
            self.notify();
        }
        dropped
    }

    /// The live entries, for `store.json`.
    pub fn snapshot(&self) -> KvSnapshot {
        KvSnapshot {
            entries: self.entries(""),
        }
    }

    /// Replaces the contents with a saved snapshot. Expired entries are dropped, and so
    /// are entries that do not fit the limits, so an edited file cannot break the store.
    pub fn restore(&self, snapshot: KvSnapshot) {
        let now = now_ms();
        {
            let mut inner = self.lock();
            *inner = Inner::default();
            for entry in snapshot.entries {
                if entry.expires.is_some_and(|deadline| deadline <= now) {
                    continue;
                }
                if inner.put(&entry.key, entry.value, None, now).is_err() {
                    continue;
                }
                if let Some(stored) = inner.entries.get_mut(&entry.key) {
                    stored.updated = entry.updated;
                    stored.expires = entry.expires;
                }
            }
        }
        self.notify();
    }
}

fn number_value(number: f64) -> Value {
    // Integers stay integers in the file and in JSON.parse, instead of becoming 3.0.
    if number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 {
        Value::from(number as i64)
    } else {
        Value::from(number)
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn concurrent_increments_add_up_exactly() {
        let store = Arc::new(KvStore::new());
        let threads: Vec<_> = (0..16)
            .map(|_| {
                let store = Arc::clone(&store);
                thread::spawn(move || {
                    for _ in 0..1000 {
                        store.increment("hits", 1.0).unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(store.get("hits"), Some(json!(16_000)));
    }

    #[test]
    fn update_sees_the_latest_value_and_returns_the_new_one() {
        let store = KvStore::new();
        let made = store
            .update("list", |current| {
                assert_eq!(current, None);
                json!([1])
            })
            .unwrap();
        assert_eq!(made, json!([1]));
        store.set("list", json!([1, 2]), None).unwrap();
        let made = store
            .update("list", |current| {
                let mut list = current.unwrap();
                list.as_array_mut().unwrap().push(json!(3));
                list
            })
            .unwrap();
        assert_eq!(made, json!([1, 2, 3]));
        assert_eq!(store.get("list"), Some(json!([1, 2, 3])));
    }

    #[test]
    fn concurrent_updates_do_not_lose_writes() {
        let store = Arc::new(KvStore::new());
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let store = Arc::clone(&store);
                thread::spawn(move || {
                    for _ in 0..500 {
                        store
                            .update("n", |current| {
                                json!(current.and_then(|v| v.as_i64()).unwrap_or(0) + 1)
                            })
                            .unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(store.get("n"), Some(json!(4000)));
    }

    #[test]
    fn increment_refuses_a_value_that_is_not_a_number() {
        let store = KvStore::new();
        store.set("name", json!("Ada"), None).unwrap();
        assert_eq!(
            store.increment("name", 1.0),
            Err(KvError::NotANumber("name".into()))
        );
        assert_eq!(store.get("name"), Some(json!("Ada")), "left alone");
        assert_eq!(store.increment("fresh", 2.5).unwrap(), 2.5);
        assert_eq!(store.increment("fresh", -0.5).unwrap(), 2.0);
        assert_eq!(store.get("fresh"), Some(json!(2)));
        store.set("big", json!(f64::MAX), None).unwrap();
        assert_eq!(
            store.increment("big", f64::MAX),
            Err(KvError::NotANumber("big".into()))
        );
    }

    #[test]
    fn a_value_with_a_ttl_expires() {
        let store = KvStore::new();
        store
            .set("token", json!("t"), Some(Duration::from_millis(20)))
            .unwrap();
        store.set("kept", json!(1), None).unwrap();
        assert_eq!(store.get("token"), Some(json!("t")));
        assert_eq!(store.len(), 2);
        thread::sleep(Duration::from_millis(60));
        assert_eq!(store.get("token"), None);
        assert_eq!(store.keys(""), vec!["kept".to_owned()]);
        assert_eq!(store.len(), 1);
        assert!(!store.delete("token"), "deleting an expired key is a no-op");
        assert_eq!(store.sweep(), 0, "delete already dropped it");

        store
            .set("token", json!("t"), Some(Duration::from_millis(20)))
            .unwrap();
        thread::sleep(Duration::from_millis(60));
        assert_eq!(store.sweep(), 1);
        assert_eq!(store.sweep(), 0);
        // An expired key counts as absent for `update` and `increment` too.
        store
            .set("n", json!(5), Some(Duration::from_millis(20)))
            .unwrap();
        thread::sleep(Duration::from_millis(60));
        assert_eq!(store.increment("n", 1.0).unwrap(), 1.0);
        assert_eq!(
            store.get("n"),
            Some(json!(1)),
            "the new value has no deadline"
        );
        assert_eq!(store.entries("n")[0].expires, None);
    }

    #[test]
    fn set_without_a_ttl_keeps_an_earlier_deadline() {
        let store = KvStore::new();
        store
            .set("k", json!(1), Some(Duration::from_secs(3600)))
            .unwrap();
        let deadline = store.entries("")[0].expires.unwrap();
        store.set("k", json!(2), None).unwrap();
        assert_eq!(store.entries("")[0].expires, Some(deadline));
        store.update("k", |_| json!(3)).unwrap();
        assert_eq!(store.entries("")[0].expires, Some(deadline));
    }

    #[test]
    fn keys_are_checked() {
        let store = KvStore::new();
        assert_eq!(
            store.set("", json!(1), None),
            Err(KvError::InvalidKey(String::new()))
        );
        assert_eq!(
            store.set("", json!(1), None).unwrap_err().to_string(),
            "A store key cannot be empty"
        );
        let long = "k".repeat(MAX_KEY_BYTES + 1);
        assert_eq!(
            store.set(&long, json!(1), None),
            Err(KvError::InvalidKey(long.clone()))
        );
        store
            .set(&"k".repeat(MAX_KEY_BYTES), json!(1), None)
            .unwrap();
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn the_key_count_is_limited() {
        let store = KvStore::new();
        for n in 0..MAX_KEYS {
            store.set(&format!("k{n}"), json!(n), None).unwrap();
        }
        assert_eq!(
            store.set("one more", json!(1), None),
            Err(KvError::TooManyKeys)
        );
        assert_eq!(
            KvError::TooManyKeys.to_string(),
            "The store holds 10000 keys already"
        );
        // Overwriting an existing key is fine, and so is replacing an expired one.
        store.set("k0", json!("new"), None).unwrap();
        assert!(store.delete("k1"));
        store.set("one more", json!(1), None).unwrap();
        assert_eq!(store.len(), MAX_KEYS);
    }

    #[test]
    fn a_value_is_limited() {
        let store = KvStore::new();
        let big = "x".repeat(MAX_VALUE_BYTES);
        let err = store.set("big", json!(big), None).unwrap_err();
        assert!(
            matches!(err, KvError::ValueTooLarge { ref key, bytes } if key == "big" && bytes == MAX_VALUE_BYTES + 2),
            "{err:?}"
        );
        assert_eq!(
            err.to_string(),
            "The value of \"big\" is 262146 bytes; the store keeps at most 256 KB per key"
        );
        assert_eq!(store.get("big"), None);
        store
            .set("fits", json!("x".repeat(MAX_VALUE_BYTES - 2)), None)
            .unwrap();
    }

    #[test]
    fn the_total_is_limited() {
        let store = KvStore::new();
        let value = json!("x".repeat(MAX_VALUE_BYTES - 2));
        let per_entry = MAX_VALUE_BYTES + 4; // the key "k00" plus the quoted value
        let fits = MAX_TOTAL_BYTES / per_entry;
        for n in 0..fits {
            store.set(&format!("k{n:02}"), value.clone(), None).unwrap();
        }
        assert_eq!(
            store.set("k99", value.clone(), None),
            Err(KvError::StoreFull)
        );
        assert_eq!(
            KvError::StoreFull.to_string(),
            "The store is full: it keeps at most 16 MB in all"
        );
        // Room comes back when something goes, or when a value gets smaller.
        assert!(store.delete("k00"));
        store.set("k99", value.clone(), None).unwrap();
        assert_eq!(
            store.set("k98", value.clone(), None),
            Err(KvError::StoreFull)
        );
        store.set("k99", json!(1), None).unwrap();
        store.set("k98", json!("y".repeat(1000)), None).unwrap();
        store.clear();
        store.set("k00", value, None).unwrap();
    }

    #[test]
    fn keys_by_prefix_come_sorted() {
        let store = KvStore::new();
        for key in ["session:b", "other", "session:a", "session", "sessions"] {
            store.set(key, json!(1), None).unwrap();
        }
        assert_eq!(store.keys("session:"), vec!["session:a", "session:b"]);
        assert_eq!(
            store.keys("session"),
            vec!["session", "session:a", "session:b", "sessions"]
        );
        assert_eq!(
            store.keys(""),
            vec!["other", "session", "session:a", "session:b", "sessions"]
        );
        assert!(store.keys("nothing").is_empty());
        let entries = store.entries("session:");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key, "session:a");
        assert_eq!(entries[0].value, json!(1));
        assert!(entries[0].updated > 0);
        assert_eq!(entries[0].expires, None);
    }

    #[test]
    fn delete_and_clear() {
        let store = KvStore::new();
        store.set("a", json!(1), None).unwrap();
        store.set("b", json!(2), None).unwrap();
        assert!(store.delete("a"));
        assert!(!store.delete("a"));
        assert!(!store.delete("never"));
        assert_eq!(store.len(), 1);
        store.clear();
        assert!(store.is_empty());
        assert_eq!(store.get("b"), None);
    }

    #[test]
    fn a_snapshot_round_trips_and_drops_the_expired() {
        let store = KvStore::new();
        store.set("kept", json!({ "n": 1 }), None).unwrap();
        store
            .set("later", json!("x"), Some(Duration::from_secs(3600)))
            .unwrap();
        store
            .set("gone", json!("y"), Some(Duration::from_millis(20)))
            .unwrap();
        thread::sleep(Duration::from_millis(60));
        let snapshot = store.snapshot();
        assert_eq!(snapshot.entries.len(), 2, "expired entries are not saved");

        let json = serde_json::to_string(&snapshot).unwrap();
        let parsed: KvSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, snapshot);

        let restored = KvStore::new();
        restored.set("stale", json!(0), None).unwrap();
        restored.restore(parsed);
        assert_eq!(restored.keys(""), vec!["kept", "later"], "restore replaces");
        assert_eq!(restored.entries(""), snapshot.entries, "times come back");

        // A file saved before a key expired loads without it.
        let mut old = store.snapshot();
        old.entries.push(KvEntry {
            key: "expired".into(),
            value: json!(1),
            updated: 0,
            expires: Some(1),
        });
        old.entries.push(KvEntry {
            key: String::new(),
            value: json!(1),
            updated: 0,
            expires: None,
        });
        restored.restore(old);
        assert_eq!(restored.keys(""), vec!["kept", "later"]);
    }

    #[test]
    fn changes_are_signalled_and_reads_are_not() {
        let store = KvStore::new();
        let mut changes = store.subscribe();
        let mut saw_change = move || {
            let changed = changes.has_changed().unwrap();
            changes.borrow_and_update();
            changed
        };
        assert!(!saw_change());

        store.set("a", json!(1), None).unwrap();
        assert!(saw_change());
        store.get("a");
        store.keys("");
        store.entries("");
        store.len();
        store.snapshot();
        assert!(!saw_change(), "reads do not count");
        assert!(store.set("", json!(1), None).is_err());
        assert!(!saw_change(), "a refused write does not count");

        store.update("a", |_| json!(2)).unwrap();
        assert!(saw_change());
        store.increment("a", 1.0).unwrap();
        assert!(saw_change());
        store.delete("missing");
        assert!(!saw_change(), "deleting nothing does not count");
        store.delete("a");
        assert!(saw_change());
        store.clear();
        assert!(!saw_change(), "clearing an empty store does not count");
        store.set("a", json!(1), None).unwrap();
        saw_change();
        store.clear();
        assert!(saw_change());
        store.restore(KvSnapshot::default());
        assert!(saw_change());
    }
}
