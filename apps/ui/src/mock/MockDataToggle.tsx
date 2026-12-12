/**
 * DEV ONLY. Flips the mock between its datasets (`?cadence_mock=`) for
 * stress-testing layouts. The data changes inside the mock, at the same
 * boundary real data enters, so the components under test are untouched.
 * Never rendered against the real bridge (see main.tsx).
 */

const STATES = [
  { label: 'Demo data', mode: null },
  { label: 'Worst case', mode: 'worst' },
  { label: 'No results', mode: 'empty' },
  { label: 'Offline', mode: 'offline' },
] as const;

export function MockDataToggle() {
  const current = new URLSearchParams(location.search).get('cadence_mock');
  const pick = (mode: string | null) => {
    const url = new URL(location.href);
    if (mode) url.searchParams.set('cadence_mock', mode);
    else url.searchParams.delete('cadence_mock');
    location.assign(url);
  };
  return (
    <div
      role="group"
      aria-label="Mock data"
      style={{
        position: 'fixed', left: '50%', bottom: 112, transform: 'translateX(-50%)', zIndex: 2147483647,
        display: 'flex', gap: 2, padding: 3, borderRadius: 999, background: '#3a3a3c',
        font: '12px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif',
      }}
    >
      {STATES.map((s) => {
        const on = (s.mode ?? null) === (STATES.some((x) => x.mode === current) ? current : null);
        return (
          <button
            key={s.label}
            onClick={() => pick(s.mode)}
            aria-pressed={on}
            style={{ height: 24, padding: '0 10px', border: 0, borderRadius: 999, cursor: 'pointer', background: on ? '#fff' : 'transparent', color: on ? '#111' : '#d1d1d6', font: 'inherit' }}
          >
            {s.label}
          </button>
        );
      })}
    </div>
  );
}
