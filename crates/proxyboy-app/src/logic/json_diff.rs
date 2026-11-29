//! Structural comparison of two JSON documents, laid out as side-by-side rows.
//! Port of `src/lib/jsonDiff.ts`.
//!
//! Objects are compared member by member (member order never counts as a difference).
//! Arrays are aligned the way a text diff aligns lines: equal items anchor the alignment,
//! and the items between anchors are paired by similarity, so one inserted item shows as
//! one addition instead of shifting every item after it.
//!
//! JSON values are `serde_json::Value` (with `preserve_order`, so a document keeps its
//! member order). Numbers compare and print the way JavaScript does: `1.0` is `1`.

use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;

/// Which kind of container a bracket belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Object,
    Array,
}

impl Container {
    fn open(self) -> &'static str {
        match self {
            Container::Object => "{",
            Container::Array => "[",
        }
    }
    fn close(self) -> &'static str {
        match self {
            Container::Object => "}",
            Container::Array => "]",
        }
    }
    fn empty(self) -> &'static str {
        match self {
            Container::Object => "{}",
            Container::Array => "[]",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LineToken {
    /// null, a boolean, a number or a string.
    Scalar(Value),
    Open(Container),
    Close(Container),
    Empty(Container),
}

impl LineToken {
    /// The bracket text of a container token: `{`, `}`, `[`, `]`, `{}` or `[]`.
    pub fn bracket(&self) -> Option<&'static str> {
        match self {
            LineToken::Scalar(_) => None,
            LineToken::Open(c) => Some(c.open()),
            LineToken::Close(c) => Some(c.close()),
            LineToken::Empty(c) => Some(c.empty()),
        }
    }
}

/// One line of a pretty-printed document.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub indent: usize,
    /// Object member name, or None for array items, closing brackets and the root.
    pub key: Option<String>,
    pub token: LineToken,
    pub comma: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Same,
    Added,
    Removed,
    Changed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffRow {
    pub kind: RowKind,
    /// None where the line exists on the other side only.
    pub left: Option<Line>,
    pub right: Option<Line>,
    /// Where the value on this row lives, e.g. `$.items[2].name`.
    pub path: String,
    /// Index into `differences`; None on unchanged rows (-1 in the TS).
    pub diff: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DifferenceKind {
    Added,
    Removed,
    Changed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    pub kind: DifferenceKind,
    pub path: String,
    /// Where the value lives in each document, None on the side that lacks it. They differ
    /// from `path` and from each other when array items were paired across different indexes.
    pub left_path: Option<String>,
    pub right_path: Option<String>,
    /// Index of the first row that shows it.
    pub row: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JsonDiff {
    pub rows: Vec<DiffRow>,
    pub differences: Vec<Difference>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffOptions {
    /// Lay out object members alphabetically instead of in document order.
    pub sort_keys: bool,
}

/// Above this many cells (items left x items right) arrays are aligned by position only.
const MAX_LCS_CELLS: usize = 4_000_000;
/// Same for pairing the unequal items between two anchors, which costs more per cell.
const MAX_GAP_CELLS: usize = 250_000;

fn is_container(value: &Value) -> bool {
    matches!(value, Value::Object(_) | Value::Array(_))
}

/// JavaScript's `Number#toString` for a finite double.
fn js_number(f: f64) -> String {
    if f == 0.0 {
        return "0".to_string();
    }
    let abs = f.abs();
    if !(1e-6..1e21).contains(&abs) {
        let text = format!("{f:e}");
        return match text.split_once('e') {
            Some((mantissa, exp)) if !exp.starts_with('-') => format!("{mantissa}e+{exp}"),
            _ => text,
        };
    }
    format!("{f}")
}

/// `JSON.stringify` of a scalar.
pub fn scalar_json(value: &Value) -> String {
    scalar_text(value)
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::Number(n) => js_number(n.as_f64().unwrap_or(0.0)),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// `===` on two scalars (numbers compare as doubles).
fn scalar_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// JavaScript's default `sort()` order: by UTF-16 code unit.
fn utf16_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

fn is_identifier(key: &str) -> bool {
    let mut chars = key.chars();
    let ok_first =
        matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_' || c == '$');
    ok_first && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

pub fn member_path(path: &str, key: &str) -> String {
    if is_identifier(key) {
        format!("{path}.{key}")
    } else {
        format!("{path}[{}]", serde_json::to_string(key).unwrap_or_default())
    }
}

/// Member order for an object pair: the left document's order, with members found only
/// on the right slotted in where they appear there.
fn merge_keys(left: &[String], right: &[String], sort: bool) -> Vec<String> {
    if sort {
        let mut all: Vec<String> = Vec::new();
        for key in left.iter().chain(right) {
            if !all.contains(key) {
                all.push(key.clone());
            }
        }
        all.sort_by(|a, b| utf16_cmp(a, b));
        return all;
    }
    let in_left: std::collections::HashSet<&String> = left.iter().collect();
    let right_index: HashMap<&String, usize> =
        right.iter().enumerate().map(|(i, k)| (k, i)).collect();
    let mut out = Vec::new();
    let mut next = 0;
    let flush_right_only = |next: &mut usize, until: usize, out: &mut Vec<String>| {
        while *next < until {
            if !in_left.contains(&right[*next]) {
                out.push(right[*next].clone());
            }
            *next += 1;
        }
    };
    for key in left {
        if let Some(&at) = right_index.get(key) {
            if at >= next {
                flush_right_only(&mut next, at, &mut out);
                next = at + 1;
            }
        }
        out.push(key.clone());
    }
    flush_right_only(&mut next, right.len(), &mut out);
    out
}

/// Text that is equal for equal values, whatever their member order.
struct Canonicalizer {
    cache: RefCell<HashMap<*const Value, String>>,
}

impl Canonicalizer {
    fn new() -> Self {
        Self {
            cache: RefCell::new(HashMap::new()),
        }
    }

    fn canonical(&self, value: &Value) -> String {
        if !is_container(value) {
            return scalar_text(value);
        }
        let ptr = value as *const Value;
        if let Some(cached) = self.cache.borrow().get(&ptr) {
            return cached.clone();
        }
        let text = match value {
            Value::Array(items) => {
                let parts: Vec<String> = items.iter().map(|v| self.canonical(v)).collect();
                format!("[{}]", parts.join(","))
            }
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort_by(|a, b| utf16_cmp(a, b));
                let parts: Vec<String> = keys
                    .iter()
                    .map(|k| {
                        format!(
                            "{}:{}",
                            serde_json::to_string(k).unwrap_or_default(),
                            self.canonical(&map[*k])
                        )
                    })
                    .collect();
                format!("{{{}}}", parts.join(","))
            }
            _ => unreachable!(),
        };
        self.cache.borrow_mut().insert(ptr, text.clone());
        text
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrayStep {
    Pair { i: usize, j: usize },
    Del { i: usize },
    Ins { j: usize },
}

/// Longest common subsequence of a[a0..a1) and b[b0..b1), as index pairs.
fn lcs_anchors(
    a: &[usize],
    b: &[usize],
    a0: usize,
    a1: usize,
    b0: usize,
    b1: usize,
) -> Vec<(usize, usize)> {
    let n = a1 - a0;
    let m = b1 - b0;
    let width = m + 1;
    let mut table = vec![0u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i * width + j] = if a[a0 + i] == b[b0 + j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut anchors = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[a0 + i] == b[b0 + j] {
            anchors.push((a0 + i, b0 + j));
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    anchors
}

/// Aligns two arrays. Every left item ends up in a `Pair` or a `Del`, every right item in
/// a `Pair` or an `Ins`, in document order.
fn align_arrays(left: &[Value], right: &[Value], canon: &Canonicalizer) -> Vec<ArrayStep> {
    let mut ids: HashMap<String, usize> = HashMap::new();
    let mut id_of = |value: &Value| {
        let key = canon.canonical(value);
        let next = ids.len();
        *ids.entry(key).or_insert(next)
    };
    let a: Vec<usize> = left.iter().map(&mut id_of).collect();
    let b: Vec<usize> = right.iter().map(&mut id_of).collect();
    let mut anchors = Vec::new();
    find_anchors(&a, &b, 0, a.len(), 0, b.len(), &mut anchors);

    let mut steps = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (ai, bj) in anchors {
        pair_gap(left, right, &a, &b, i, ai, j, bj, canon, &mut steps);
        steps.push(ArrayStep::Pair { i: ai, j: bj });
        i = ai + 1;
        j = bj + 1;
    }
    pair_gap(
        left,
        right,
        &a,
        &b,
        i,
        a.len(),
        j,
        b.len(),
        canon,
        &mut steps,
    );
    steps
}

/// Equal items of a[a0..a1) and b[b0..b1) to align on, in order, appended to `out`.
/// Exact (longest common subsequence) when the range is small enough; otherwise items
/// that occur once on each side anchor the range first (as in a patience diff), and the
/// pieces between them are searched again.
fn find_anchors(
    a: &[usize],
    b: &[usize],
    mut a0: usize,
    a1: usize,
    mut b0: usize,
    b1: usize,
    out: &mut Vec<(usize, usize)>,
) {
    // Equal runs at either end need no search.
    while a0 < a1 && b0 < b1 && a[a0] == b[b0] {
        out.push((a0, b0));
        a0 += 1;
        b0 += 1;
    }
    let mut tail = 0;
    while a1 - tail > a0 && b1 - tail > b0 && a[a1 - tail - 1] == b[b1 - tail - 1] {
        tail += 1;
    }
    let n = a1 - tail - a0;
    let m = b1 - tail - b0;
    if n > 0 && m > 0 {
        if n * m <= MAX_LCS_CELLS {
            out.extend(lcs_anchors(a, b, a0, a0 + n, b0, b0 + m));
        } else {
            let unique = unique_anchors(a, b, a0, a0 + n, b0, b0 + m);
            let (mut i, mut j) = (a0, b0);
            for &(ai, bj) in &unique {
                find_anchors(a, b, i, ai, j, bj, out);
                out.push((ai, bj));
                i = ai + 1;
                j = bj + 1;
            }
            // Without unique items there is nothing to split on; the range stays one gap.
            if !unique.is_empty() {
                find_anchors(a, b, i, a0 + n, j, b0 + m, out);
            }
        }
    }
    for k in (1..=tail).rev() {
        out.push((a1 - k, b1 - k));
    }
}

/// Items that occur exactly once in each range, longest run that keeps the same order on both sides.
fn unique_anchors(
    a: &[usize],
    b: &[usize],
    a0: usize,
    a1: usize,
    b0: usize,
    b1: usize,
) -> Vec<(usize, usize)> {
    // Position of an id's only occurrence, or None once it occurs twice.
    let count = |ids: &[usize], from: usize, to: usize| {
        let mut seen: HashMap<usize, Option<usize>> = HashMap::new();
        for (k, &id) in ids.iter().enumerate().take(to).skip(from) {
            let entry = seen.entry(id);
            entry.and_modify(|v| *v = None).or_insert(Some(k));
        }
        seen
    };
    let in_a = count(a, a0, a1);
    let in_b = count(b, b0, b1);
    let mut candidates: Vec<(usize, usize)> = Vec::new();
    for (i, id) in a.iter().enumerate().take(a1).skip(a0) {
        if let (Some(Some(only)), Some(Some(j))) = (in_a.get(id), in_b.get(id)) {
            if *only == i {
                candidates.push((i, *j));
            }
        }
    }
    // Longest increasing subsequence of the right-hand positions (patience sorting).
    let mut tops: Vec<usize> = Vec::new();
    let mut previous: Vec<isize> = vec![-1; candidates.len()];
    for k in 0..candidates.len() {
        let j = candidates[k].1;
        let (mut lo, mut hi) = (0, tops.len());
        while lo < hi {
            let mid = (lo + hi) >> 1;
            if candidates[tops[mid]].1 < j {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        previous[k] = if lo > 0 { tops[lo - 1] as isize } else { -1 };
        if lo == tops.len() {
            tops.push(k);
        } else {
            tops[lo] = k;
        }
    }
    let mut result = Vec::new();
    let mut k = tops.last().map_or(-1, |&t| t as isize);
    while k >= 0 {
        result.push(candidates[k as usize]);
        k = previous[k as usize];
    }
    result.reverse();
    result
}

/// How alike two items are, from 0 (unrelated: shown as a removal and an addition) to 1 (equal).
fn similarity(x: &Value, y: &Value, canon: &Canonicalizer) -> f64 {
    if let (Value::Object(xm), Value::Object(ym)) = (x, y) {
        let mut shared = 0usize;
        let mut equal = 0usize;
        for (key, xv) in xm {
            let Some(yv) = ym.get(key) else { continue };
            shared += 1;
            if canon.canonical(xv) == canon.canonical(yv) {
                equal += 1;
            }
        }
        let union = xm.len() + ym.len() - shared;
        // A member with the same name but another value still says the items are related.
        return if union == 0 {
            1.0
        } else {
            (equal as f64 + 0.3 * (shared - equal) as f64) / union as f64
        };
    }
    if x.is_array() && y.is_array() {
        return 0.5;
    }
    if !is_container(x) && !is_container(y) {
        return if std::mem::discriminant(x) == std::mem::discriminant(y) {
            0.5
        } else {
            0.4
        };
    }
    0.0
}

/// Pairs the unequal items left[i0..i1) and right[j0..j1) that lie between two anchors,
/// keeping order and maximising the total similarity of the pairs.
#[allow(clippy::too_many_arguments)]
fn pair_gap(
    left: &[Value],
    right: &[Value],
    a: &[usize],
    b: &[usize],
    i0: usize,
    i1: usize,
    j0: usize,
    j1: usize,
    canon: &Canonicalizer,
    steps: &mut Vec<ArrayStep>,
) {
    let p = i1 - i0;
    let q = j1 - j0;
    if p == 0 || q == 0 || p * q > MAX_GAP_CELLS {
        let paired = p.min(q);
        for k in 0..paired {
            steps.push(ArrayStep::Pair {
                i: i0 + k,
                j: j0 + k,
            });
        }
        for i in i0 + paired..i1 {
            steps.push(ArrayStep::Del { i });
        }
        for j in j0 + paired..j1 {
            steps.push(ArrayStep::Ins { j });
        }
        return;
    }
    let width = q + 1;
    let mut score = vec![0f64; (p + 1) * width];
    let mut sims = vec![0f64; p * q];
    for i in 1..=p {
        for j in 1..=q {
            let sim = if a[i0 + i - 1] == b[j0 + j - 1] {
                1.0
            } else {
                similarity(&left[i0 + i - 1], &right[j0 + j - 1], canon)
            };
            sims[(i - 1) * q + j - 1] = sim;
            let mut best = score[(i - 1) * width + j].max(score[i * width + j - 1]);
            if sim > 0.0 {
                best = best.max(score[(i - 1) * width + j - 1] + sim);
            }
            score[i * width + j] = best;
        }
    }
    let mut backwards = Vec::new();
    let (mut i, mut j) = (p, q);
    while i > 0 && j > 0 {
        let sim = sims[(i - 1) * q + j - 1];
        if sim > 0.0 && score[i * width + j] == score[(i - 1) * width + j - 1] + sim {
            backwards.push(ArrayStep::Pair {
                i: i0 + i - 1,
                j: j0 + j - 1,
            });
            i -= 1;
            j -= 1;
        } else if score[(i - 1) * width + j] >= score[i * width + j - 1] {
            backwards.push(ArrayStep::Del { i: i0 + i - 1 });
            i -= 1;
        } else {
            backwards.push(ArrayStep::Ins { j: j0 + j - 1 });
            j -= 1;
        }
    }
    while i > 0 {
        backwards.push(ArrayStep::Del { i: i0 + i - 1 });
        i -= 1;
    }
    while j > 0 {
        backwards.push(ArrayStep::Ins { j: j0 + j - 1 });
        j -= 1;
    }
    steps.extend(backwards.into_iter().rev());
}

/// Pretty-printed lines of one value, two spaces per level as `JSON.stringify(value, null, 2)` would.
fn push_lines(
    value: &Value,
    key: Option<&str>,
    indent: usize,
    comma: bool,
    sort_keys: bool,
    out: &mut Vec<Line>,
) {
    let key_owned = key.map(str::to_string);
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                out.push(Line {
                    indent,
                    key: key_owned,
                    token: LineToken::Empty(Container::Array),
                    comma,
                });
                return;
            }
            out.push(Line {
                indent,
                key: key_owned,
                token: LineToken::Open(Container::Array),
                comma: false,
            });
            for (index, item) in items.iter().enumerate() {
                push_lines(
                    item,
                    None,
                    indent + 1,
                    index + 1 < items.len(),
                    sort_keys,
                    out,
                );
            }
            out.push(Line {
                indent,
                key: None,
                token: LineToken::Close(Container::Array),
                comma,
            });
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            if sort_keys {
                keys.sort_by(|a, b| utf16_cmp(a, b));
            }
            if keys.is_empty() {
                out.push(Line {
                    indent,
                    key: key_owned,
                    token: LineToken::Empty(Container::Object),
                    comma,
                });
                return;
            }
            out.push(Line {
                indent,
                key: key_owned,
                token: LineToken::Open(Container::Object),
                comma: false,
            });
            for (index, member) in keys.iter().enumerate() {
                push_lines(
                    &map[*member],
                    Some(member),
                    indent + 1,
                    index + 1 < keys.len(),
                    sort_keys,
                    out,
                );
            }
            out.push(Line {
                indent,
                key: None,
                token: LineToken::Close(Container::Object),
                comma,
            });
        }
        scalar => out.push(Line {
            indent,
            key: key_owned,
            token: LineToken::Scalar(scalar.clone()),
            comma,
        }),
    }
}

struct Differ {
    rows: Vec<DiffRow>,
    differences: Vec<Difference>,
    canon: Canonicalizer,
    sort_keys: bool,
}

impl Differ {
    fn same(&mut self, left: Line, right: Line, path: &str) {
        self.rows.push(DiffRow {
            kind: RowKind::Same,
            left: Some(left),
            right: Some(right),
            path: path.to_string(),
            diff: None,
        });
    }

    /// A value present on one side only.
    #[allow(clippy::too_many_arguments)]
    fn one_side(
        &mut self,
        value: &Value,
        key: Option<&str>,
        indent: usize,
        comma: bool,
        path: &str,
        side_path: &str,
        removed: bool,
    ) {
        let mut lines = Vec::new();
        push_lines(value, key, indent, comma, self.sort_keys, &mut lines);
        let (kind, row_kind) = if removed {
            (DifferenceKind::Removed, RowKind::Removed)
        } else {
            (DifferenceKind::Added, RowKind::Added)
        };
        self.differences.push(Difference {
            kind,
            path: path.to_string(),
            left_path: removed.then(|| side_path.to_string()),
            right_path: (!removed).then(|| side_path.to_string()),
            row: self.rows.len(),
        });
        let diff = Some(self.differences.len() - 1);
        for line in lines {
            let (left, right) = if removed {
                (Some(line), None)
            } else {
                (None, Some(line))
            };
            self.rows.push(DiffRow {
                kind: row_kind,
                left,
                right,
                path: path.to_string(),
                diff,
            });
        }
    }

    /// A value replaced by another one that cannot be compared member by member.
    #[allow(clippy::too_many_arguments)]
    fn replaced(
        &mut self,
        l: &Value,
        r: &Value,
        key: Option<&str>,
        indent: usize,
        left_comma: bool,
        right_comma: bool,
        path: &str,
        right_path: &str,
    ) {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        push_lines(l, key, indent, left_comma, self.sort_keys, &mut a);
        push_lines(r, key, indent, right_comma, self.sort_keys, &mut b);
        self.differences.push(Difference {
            kind: DifferenceKind::Changed,
            path: path.to_string(),
            left_path: Some(path.to_string()),
            right_path: Some(right_path.to_string()),
            row: self.rows.len(),
        });
        let diff = Some(self.differences.len() - 1);
        for k in 0..a.len().max(b.len()) {
            self.rows.push(DiffRow {
                kind: RowKind::Changed,
                left: a.get(k).cloned(),
                right: b.get(k).cloned(),
                path: path.to_string(),
                diff,
            });
        }
    }

    /// `path` is where the pair lives on the left, `right_path` where it lives on the right.
    #[allow(clippy::too_many_arguments)]
    fn walk(
        &mut self,
        l: &Value,
        r: &Value,
        key: Option<&str>,
        indent: usize,
        left_comma: bool,
        right_comma: bool,
        path: &str,
        right_path: &str,
    ) {
        let k = key.map(str::to_string);
        let line = |token: LineToken, key: Option<String>, comma: bool| Line {
            indent,
            key,
            token,
            comma,
        };
        match (l, r) {
            (Value::Object(lm), Value::Object(rm)) => {
                let lkeys: Vec<String> = lm.keys().cloned().collect();
                let rkeys: Vec<String> = rm.keys().cloned().collect();
                let keys = merge_keys(&lkeys, &rkeys, self.sort_keys);
                if keys.is_empty() {
                    self.same(
                        line(LineToken::Empty(Container::Object), k.clone(), left_comma),
                        line(LineToken::Empty(Container::Object), k, right_comma),
                        path,
                    );
                    return;
                }
                self.same(
                    line(LineToken::Open(Container::Object), k.clone(), false),
                    line(LineToken::Open(Container::Object), k, false),
                    path,
                );
                let last_left = keys.iter().rev().find(|m| lm.contains_key(*m)).cloned();
                let last_right = keys.iter().rev().find(|m| rm.contains_key(*m)).cloned();
                for member in &keys {
                    let child_path = member_path(path, member);
                    let child_right = member_path(right_path, member);
                    match (lm.get(member), rm.get(member)) {
                        (Some(lv), Some(rv)) => self.walk(
                            lv,
                            rv,
                            Some(member),
                            indent + 1,
                            Some(member) != last_left.as_ref(),
                            Some(member) != last_right.as_ref(),
                            &child_path,
                            &child_right,
                        ),
                        (Some(lv), None) => self.one_side(
                            lv,
                            Some(member),
                            indent + 1,
                            Some(member) != last_left.as_ref(),
                            &child_path,
                            &child_path,
                            true,
                        ),
                        (None, Some(rv)) => self.one_side(
                            rv,
                            Some(member),
                            indent + 1,
                            Some(member) != last_right.as_ref(),
                            &child_path,
                            &child_right,
                            false,
                        ),
                        (None, None) => {}
                    }
                }
                self.same(
                    line(LineToken::Close(Container::Object), None, left_comma),
                    line(LineToken::Close(Container::Object), None, right_comma),
                    path,
                );
            }
            (Value::Array(la), Value::Array(ra)) => {
                if la.is_empty() && ra.is_empty() {
                    self.same(
                        line(LineToken::Empty(Container::Array), k.clone(), left_comma),
                        line(LineToken::Empty(Container::Array), k, right_comma),
                        path,
                    );
                    return;
                }
                self.same(
                    line(LineToken::Open(Container::Array), k.clone(), false),
                    line(LineToken::Open(Container::Array), k, false),
                    path,
                );
                for step in align_arrays(la, ra, &self.canon) {
                    match step {
                        ArrayStep::Pair { i, j } => self.walk(
                            &la[i],
                            &ra[j],
                            None,
                            indent + 1,
                            i + 1 < la.len(),
                            j + 1 < ra.len(),
                            &format!("{path}[{i}]"),
                            &format!("{right_path}[{j}]"),
                        ),
                        ArrayStep::Del { i } => {
                            let p = format!("{path}[{i}]");
                            self.one_side(&la[i], None, indent + 1, i + 1 < la.len(), &p, &p, true);
                        }
                        ArrayStep::Ins { j } => self.one_side(
                            &ra[j],
                            None,
                            indent + 1,
                            j + 1 < ra.len(),
                            &format!("{path}[{j}]"),
                            &format!("{right_path}[{j}]"),
                            false,
                        ),
                    }
                }
                self.same(
                    line(LineToken::Close(Container::Array), None, left_comma),
                    line(LineToken::Close(Container::Array), None, right_comma),
                    path,
                );
            }
            _ if !is_container(l) && !is_container(r) && scalar_eq(l, r) => {
                self.same(
                    line(LineToken::Scalar(l.clone()), k.clone(), left_comma),
                    line(LineToken::Scalar(r.clone()), k, right_comma),
                    path,
                );
            }
            _ => self.replaced(l, r, key, indent, left_comma, right_comma, path, right_path),
        }
    }
}

pub fn diff_json(left: &Value, right: &Value, options: DiffOptions) -> JsonDiff {
    let mut differ = Differ {
        rows: Vec::new(),
        differences: Vec::new(),
        canon: Canonicalizer::new(),
        sort_keys: options.sort_keys,
    };
    differ.walk(left, right, None, 0, false, false, "$", "$");
    JsonDiff {
        rows: differ.rows,
        differences: differ.differences,
    }
}

/// A line as JSON text, for copying and for the hover title.
pub fn line_text(line: &Line) -> String {
    let key = line.key.as_ref().map_or(String::new(), |k| {
        format!("{}: ", serde_json::to_string(k).unwrap_or_default())
    });
    let token = match &line.token {
        LineToken::Scalar(v) => scalar_text(v),
        other => other.bracket().unwrap_or_default().to_string(),
    };
    format!(
        "{}{key}{token}{}",
        "  ".repeat(line.indent),
        if line.comma { "," } else { "" }
    )
}

/// `JSON.stringify(value, null, 2)`: two spaces per level, numbers as JavaScript prints them.
pub fn js_pretty(value: &Value) -> String {
    fn go(value: &Value, indent: usize, out: &mut String) {
        let pad = |n: usize| "  ".repeat(n);
        match value {
            Value::Array(items) if !items.is_empty() => {
                out.push_str("[\n");
                for (index, item) in items.iter().enumerate() {
                    out.push_str(&pad(indent + 1));
                    go(item, indent + 1, out);
                    out.push_str(if index + 1 < items.len() { ",\n" } else { "\n" });
                }
                out.push_str(&pad(indent));
                out.push(']');
            }
            Value::Object(map) if !map.is_empty() => {
                out.push_str("{\n");
                for (index, (key, item)) in map.iter().enumerate() {
                    out.push_str(&pad(indent + 1));
                    out.push_str(&serde_json::to_string(key).unwrap_or_default());
                    out.push_str(": ");
                    go(item, indent + 1, out);
                    out.push_str(if index + 1 < map.len() { ",\n" } else { "\n" });
                }
                out.push_str(&pad(indent));
                out.push('}');
            }
            Value::Array(_) => out.push_str("[]"),
            Value::Object(_) => out.push_str("{}"),
            scalar => out.push_str(&scalar_text(scalar)),
        }
    }
    let mut out = String::new();
    go(value, 0, &mut out);
    out
}

/// The part of two strings that differs: the length of their common start and common end,
/// in bytes (the TS counts UTF-16 units; bytes are what a Rust string slices by, and the
/// split never falls inside a character). The ends never overlap, so
/// `&a[start..a.len() - end]` is the changed middle.
pub fn changed_span(a: &str, b: &str) -> (usize, usize) {
    let mut start = 0;
    for (x, y) in a.chars().zip(b.chars()) {
        if x != y {
            break;
        }
        start += x.len_utf8();
    }
    let max_end = a.len().min(b.len()) - start.min(a.len().min(b.len()));
    let mut end = 0;
    for (x, y) in a[start..].chars().rev().zip(b[start..].chars().rev()) {
        if x != y || end + x.len_utf8() > max_end {
            break;
        }
        end += x.len_utf8();
    }
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const OPTS: DiffOptions = DiffOptions { sort_keys: false };

    fn kinds(diff: &JsonDiff) -> Vec<(DifferenceKind, String)> {
        diff.differences
            .iter()
            .map(|d| (d.kind, d.path.clone()))
            .collect()
    }

    #[test]
    fn member_order_is_not_a_difference() {
        let diff = diff_json(
            &json!({"a": 1, "b": [1, 2]}),
            &json!({"b": [1, 2], "a": 1}),
            OPTS,
        );
        assert!(diff.differences.is_empty());
        assert!(diff
            .rows
            .iter()
            .all(|r| r.kind == RowKind::Same && r.diff.is_none()));
    }

    #[test]
    fn one_inserted_array_item_is_one_addition() {
        let diff = diff_json(&json!([1, 2, 3, 4]), &json!([1, 2, 9, 3, 4]), OPTS);
        assert_eq!(
            kinds(&diff),
            vec![(DifferenceKind::Added, "$[2]".to_string())]
        );
        assert_eq!(diff.differences[0].right_path.as_deref(), Some("$[2]"));
        assert_eq!(diff.differences[0].left_path, None);
    }

    #[test]
    fn similar_items_are_paired_across_indexes() {
        let diff = diff_json(
            &json!([{"id": 1, "v": "a"}, {"id": 2, "v": "b"}]),
            &json!([{"id": 0, "v": "z"}, {"id": 1, "v": "a"}, {"id": 2, "v": "c"}]),
            OPTS,
        );
        let changed = diff
            .differences
            .iter()
            .find(|d| d.kind == DifferenceKind::Changed)
            .unwrap();
        assert_eq!(changed.left_path.as_deref(), Some("$[1].v"));
        assert_eq!(changed.right_path.as_deref(), Some("$[2].v"));
    }

    #[test]
    fn member_paths() {
        assert_eq!(member_path("$", "a"), "$.a");
        assert_eq!(member_path("$", "a b"), "$[\"a b\"]");
        assert_eq!(member_path("$.x", "1a"), "$.x[\"1a\"]");
    }

    #[test]
    fn rows_carry_commas_and_added_members_slot_in_where_they_appear() {
        let diff = diff_json(
            &json!({"a": 1, "c": 3}),
            &json!({"a": 1, "b": 2, "c": 3}),
            OPTS,
        );
        let texts: Vec<String> = diff
            .rows
            .iter()
            .map(|r| line_text(r.right.as_ref().unwrap()))
            .collect();
        assert_eq!(
            texts,
            vec!["{", "  \"a\": 1,", "  \"b\": 2,", "  \"c\": 3", "}"]
        );
        assert_eq!(diff.rows[2].kind, RowKind::Added);
        assert!(diff.rows[2].left.is_none());
    }

    #[test]
    fn sort_keys_lays_members_out_alphabetically() {
        let diff = diff_json(
            &json!({"b": 1, "a": 2}),
            &json!({"a": 2, "b": 1}),
            DiffOptions { sort_keys: true },
        );
        let texts: Vec<String> = diff
            .rows
            .iter()
            .map(|r| line_text(r.left.as_ref().unwrap()))
            .collect();
        assert_eq!(texts, vec!["{", "  \"a\": 2,", "  \"b\": 1", "}"]);
    }

    #[test]
    fn numbers_compare_as_javascript_does() {
        let diff = diff_json(
            &json!({"n": 1}),
            &serde_json::from_str("{\"n\": 1.0}").unwrap(),
            OPTS,
        );
        assert!(diff.differences.is_empty());
        assert_eq!(
            line_text(diff.rows[1].right.as_ref().unwrap()),
            "  \"n\": 1"
        );
    }

    #[test]
    fn a_changed_container_is_laid_out_beside_its_replacement() {
        let diff = diff_json(&json!({"a": {"x": 1}}), &json!({"a": 5}), OPTS);
        assert_eq!(
            kinds(&diff),
            vec![(DifferenceKind::Changed, "$.a".to_string())]
        );
        let rows: Vec<&DiffRow> = diff
            .rows
            .iter()
            .filter(|r| r.kind == RowKind::Changed)
            .collect();
        assert_eq!(rows.len(), 3);
        assert!(rows[1].right.is_none());
    }

    #[test]
    fn line_text_prints_key_indent_and_comma() {
        let line = Line {
            indent: 2,
            key: Some("k".into()),
            token: LineToken::Scalar(json!("v")),
            comma: true,
        };
        assert_eq!(line_text(&line), "    \"k\": \"v\",");
        let line = Line {
            indent: 0,
            key: None,
            token: LineToken::Empty(Container::Array),
            comma: false,
        };
        assert_eq!(line_text(&line), "[]");
    }

    #[test]
    fn changed_span_gives_common_start_and_end() {
        assert_eq!(changed_span("hello world", "hello brave world"), (6, 5));
        assert_eq!(changed_span("abc", "abc"), (3, 0));
        assert_eq!(changed_span("aXa", "aa"), (1, 1));
        assert_eq!(changed_span("é1", "é2"), (2, 0));
    }

    #[test]
    fn js_pretty_matches_json_stringify() {
        let value: Value =
            serde_json::from_str(r#"{"a":[1.0,2,{"b":[]}],"c":{},"d":"x\ny"}"#).unwrap();
        assert_eq!(js_pretty(&value), "{\n  \"a\": [\n    1,\n    2,\n    {\n      \"b\": []\n    }\n  ],\n  \"c\": {},\n  \"d\": \"x\\ny\"\n}");
    }

    #[test]
    fn large_arrays_still_align() {
        let left: Vec<Value> = (0..3000).map(|i| json!(i)).collect();
        let mut right = left.clone();
        right.insert(1500, json!("x"));
        let diff = diff_json(&Value::Array(left), &Value::Array(right), OPTS);
        assert_eq!(diff.differences.len(), 1);
    }
}
