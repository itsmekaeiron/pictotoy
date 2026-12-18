import { useEffect, useState } from "react";
import { LABELS, TARGETS, meets, perf, type Metric } from "./perf";
import { useWorkspaceStore } from "./store";
import { gpuAvailable } from "./viewer/gpuLook";
import { GPU_DELTA_E_P99, useGpuCheck, type GpuCheck } from "./viewer/lutCache";

const ROWS: Metric[] = ["edit", "settle", "switch", "lookGrid", "frame", "batchFrame"];

/** The run-time check of the GPU look preview against the CPU. */
function gpuText(c: GpuCheck) {
  if (!gpuAvailable) return "no WebGL2: on the CPU";
  if (c.state === "passed") return `${c.p99.toFixed(2)} (max ${c.max.toFixed(2)})`;
  if (c.state === "failed") return `${c.p99.toFixed(2)}: on the CPU`;
  if (c.state === "error") return "check failed: on the CPU";
  return c.state === "checking" ? "checking…" : "after the first look";
}

const fmt = (ms: number) => (ms >= 100 ? ms.toFixed(0) : ms.toFixed(1));

/**
 * Timings against the performance targets, for development and profiling. Ctrl+Alt+P shows or
 * hides it; nothing is measured into it from frames unless it is open.
 */
export function PerfOverlay() {
  const [open, setOpen] = useState(false);
  const [, refresh] = useState(0);
  const check = useGpuCheck();

  // Redraw a few times a second rather than on every sample, so the overlay barely moves the
  // frame timings it shows.
  useEffect(() => {
    if (!open) return;
    const timer = setInterval(() => refresh((n) => n + 1), 250);
    return () => clearInterval(timer);
  }, [open]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.altKey && !e.shiftKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        setOpen((o) => !o);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Frame gaps, only while open: the loop itself costs a little.
  useEffect(() => {
    if (!open) return;
    let last = performance.now();
    let id = requestAnimationFrame(function tick(t) {
      perf.batchRunning = useWorkspaceStore.getState().batchIds.length > 0;
      perf.frame(t - last);
      last = t;
      id = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(id);
  }, [open]);

  if (!open) return null;
  return (
    <section className="perf-overlay" aria-label="Performance">
      <header>
        <strong>Performance</strong>
        <span>ms · median / p95 / max</span>
        <button type="button" onClick={() => perf.clear()}>
          Clear
        </button>
      </header>
      <table>
        <tbody>
          {ROWS.map((m) => {
            const s = perf.summary(m);
            const frames = m === "frame" || m === "batchFrame";
            return (
              <tr key={m} className={s ? (meets(m, s) ? "is-ok" : "is-over") : undefined}>
                <th scope="row">{LABELS[m]}</th>
                <td>≤{TARGETS[m]}</td>
                <td>{s ? `${fmt(s.median)} / ${fmt(s.p95)} / ${fmt(s.max)}` : "–"}</td>
                <td>{s ? (frames ? `${perf.over(m)} long` : `n ${s.n}`) : ""}</td>
              </tr>
            );
          })}
          <tr className={check.state === "passed" ? "is-ok" : check.state === "failed" || check.state === "error" ? "is-over" : undefined}>
            <th scope="row">Looks on GPU, ΔE2000 p99</th>
            <td>≤{GPU_DELTA_E_P99}</td>
            <td colSpan={2}>{gpuText(check)}</td>
          </tr>
        </tbody>
      </table>
    </section>
  );
}
