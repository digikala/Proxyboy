import { X } from 'lucide-react';
import { DEEP_TEXT_FIELDS, PROTOCOL_FILTERS, STATUS_FILTERS, TEXT_FIELDS, TEXT_OPS, TYPE_FILTERS, isDeepField, type TextField, type TextOp } from '../lib/filters';
import { useUi } from '../store/ui';
import { Checkbox, FilterChip, IconButton, Select } from './ui';

const Divider = () => <div className="mx-0.5 h-3.5 w-px shrink-0 bg-strong" />;

/**
 * `find`: narrows the flow table by protocol, type and status, and by text in a field
 * of the list or anywhere inside the flows. Shown once asked for (⌘F) or while one of
 * its filters is set; closing it drops those filters.
 */
export function FindRow() {
  const filter = useUi((s) => s.filter);
  const findOpen = useUi((s) => s.findOpen);
  const setProtocol = useUi((s) => s.setProtocol);
  const toggleType = useUi((s) => s.toggleType);
  const toggleStatus = useUi((s) => s.toggleStatus);
  const setTextFilter = useUi((s) => s.setTextFilter);
  const closeFind = useUi((s) => s.closeFind);
  const deepMatches = useUi((s) => s.deepMatches);
  const deepSearching = useUi((s) => s.deepSearching);

  const nothingElse = filter.types.length === 0 && filter.statuses.length === 0;
  if (!findOpen && filter.protocol === 'all' && nothingElse) return null;

  // Header and body searches run in the engine and only know "contains".
  const deep = isDeepField(filter.text.field);
  const ops = deep ? TEXT_OPS.filter((o) => o.id === 'contains' || o.id === 'notContains') : TEXT_OPS;
  const deepActive = deep && filter.text.enabled && filter.text.text.trim() !== '';

  const setField = (field: TextField) => {
    const keepOp = !isDeepField(field) || filter.text.op === 'contains' || filter.text.op === 'notContains';
    setTextFilter({ field, op: keepOp ? filter.text.op : 'contains' });
  };

  return (
    <div role="search" aria-label="Find flows" className="flex shrink-0 flex-wrap items-center gap-x-1.5 gap-y-1.5 border-b border-line px-3.5 py-1.5">
      {PROTOCOL_FILTERS.map((p) => (
        <FilterChip key={p.id} active={filter.protocol === p.id && (p.id !== 'all' || nothingElse)} onClick={() => setProtocol(p.id)}>
          {p.label}
        </FilterChip>
      ))}
      <Divider />
      {TYPE_FILTERS.map((t) => (
        <FilterChip key={t.id} active={filter.types.includes(t.id)} onClick={() => toggleType(t.id)}>
          {t.label}
        </FilterChip>
      ))}
      <Divider />
      {STATUS_FILTERS.map((s) => (
        <FilterChip key={s} active={filter.statuses.includes(s)} onClick={() => toggleStatus(s)}>
          {s}
        </FilterChip>
      ))}

      <div className="flex min-w-[360px] flex-1 items-center gap-1.5">
        <Divider />
        <Checkbox checked={filter.text.enabled} onChange={(enabled) => setTextFilter({ enabled })} title="Apply the text filter" />
        <Select small aria-label="Where to look" value={filter.text.field} onChange={(e) => setField(e.target.value as TextField)} className="w-[124px] shrink-0">
          {TEXT_FIELDS.map((f) => (
            <option key={f.id} value={f.id}>
              {f.label}
            </option>
          ))}
          <optgroup label="Inside the flows">
            {DEEP_TEXT_FIELDS.map((f) => (
              <option key={f.id} value={f.id}>
                {f.label}
              </option>
            ))}
          </optgroup>
        </Select>
        <Select small aria-label="How to compare" value={filter.text.op} onChange={(e) => setTextFilter({ op: e.target.value as TextOp })} className="w-[112px] shrink-0">
          {ops.map((o) => (
            <option key={o.id} value={o.id}>
              {o.label}
            </option>
          ))}
        </Select>
        <div className="flex h-6 min-w-0 flex-1 items-center gap-1.5 rounded-[5px] border border-strong bg-field px-2 focus-within:border-wire">
          <input
            id="filter-text"
            value={filter.text.text}
            onChange={(e) => setTextFilter({ text: e.target.value, enabled: true })}
            placeholder={deep ? 'Text to find in the headers or bodies of every flow' : 'Text'}
            aria-label="Text to find"
            spellCheck={false}
            autoComplete="off"
            className="min-w-0 flex-1 bg-transparent font-mono text-[11px] text-fg placeholder:text-faint focus:outline-none"
          />
          {deepActive && (
            <span role="status" className="shrink-0 font-mono text-[10px] text-faint">
              {deepSearching ? 'searching…' : `${deepMatches?.size ?? 0} found`}
            </span>
          )}
          {filter.text.text && (
            <button type="button" aria-label="Clear the text" onClick={() => setTextFilter({ text: '' })} className="text-faint hover:text-fg">
              <X size={12} />
            </button>
          )}
        </div>
        <IconButton label="Close find (Esc)" onClick={closeFind} className="h-6 w-6">
          <X size={13} />
        </IconButton>
      </div>
    </div>
  );
}
