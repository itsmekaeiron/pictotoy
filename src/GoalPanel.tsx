// "What are you making?": the goal cards. Big in the empty state, compact at the top of the
// Convert tab; once one is picked the Convert tab shows it as one line ("Goal: Share online ·
// Change"). Never a modal and never in the way of a drop.
import { ChevronDown, Maximize2, Minimize2, Monitor, Printer, ShieldCheck, Upload, type LucideIcon } from "lucide-react";
import { useInspectorTab } from "./inspector";
import { describeOutput, GOALS, goalUnavailable, matchGoal, type Goal, type GoalId } from "./goals";
import { useLayout } from "./layout";
import { useWorkspaceStore } from "./store";
import { Hint } from "./Titlebar";

const ICONS: Record<GoalId, LucideIcon> = {
  windows: Monitor,
  share: Upload,
  smaller: Minimize2,
  perfect: ShieldCheck,
  print: Printer,
  bigger: Maximize2,
};

/** The goal the current settings match, or null. */
export function useGoal(): Goal | null {
  const settings = useWorkspaceStore((s) => s.settings);
  const formats = useWorkspaceStore((s) => s.formats);
  return matchGoal(settings, formats);
}

function pick(id: GoalId) {
  const store = useWorkspaceStore.getState();
  store.pickGoal(id);
  useLayout.getState().set({ goalPicked: true });
  const goal = GOALS.find((g) => g.id === id)!;
  store.notify(`Goal: ${goal.title}. ${goal.line}.`);
}

export function GoalCards({ big = false, labelledBy }: { big?: boolean; labelledBy: string }) {
  const formats = useWorkspaceStore((s) => s.formats);
  const upscaler = useWorkspaceStore((s) => s.upscaler);
  const current = useGoal();
  return (
    <div className={`goal-cards${big ? " is-big" : ""}`} role="group" aria-labelledby={labelledBy}>
      {GOALS.map((goal) => {
        const Icon = ICONS[goal.id];
        const why = goalUnavailable(goal, formats, upscaler);
        const on = current?.id === goal.id;
        const card = (
          <button
            key={goal.id}
            type="button"
            className={`goal-card${on ? " is-active" : ""}`}
            aria-pressed={on}
            aria-disabled={!!why}
            aria-describedby={`goal-why-${goal.id}${big ? "-big" : ""}`}
            onClick={() => {
              if (why) useWorkspaceStore.getState().notify(why);
              else pick(goal.id);
            }}
          >
            {big && <Icon size={22} aria-hidden="true" className="goal-icon" />}
            <span className="goal-title">{goal.title}</span>
            <span className="goal-line">{goal.line}</span>
            {!big && <span className="goal-tooth" aria-hidden="true" />}
            <span id={`goal-why-${goal.id}${big ? "-big" : ""}`} hidden>
              {why ?? goal.summary}
            </span>
          </button>
        );
        return why ? (
          <Hint key={goal.id} label={why}>
            {card}
          </Hint>
        ) : (
          card
        );
      })}
    </div>
  );
}

/** The top of the Convert tab: the goal (cards, or one line once picked) and "More options". */
export function GoalSection() {
  const goal = useGoal();
  const settings = useWorkspaceStore((s) => s.settings);
  const formats = useWorkspaceStore((s) => s.formats);
  const goalPicked = useLayout((s) => s.goalPicked);
  const more = useLayout((s) => s.moreOptions);
  const setLayout = useLayout((s) => s.set);
  const choosing = !goalPicked;

  return (
    <section className="setting-section goal-section" aria-labelledby="goal-heading">
      {choosing ? (
        <>
          <h3 id="goal-heading" className="goal-heading">
            What are you making?
          </h3>
          <GoalCards labelledBy="goal-heading" />
        </>
      ) : (
        <div className="goal-row">
          <h3 id="goal-heading" className="goal-current">
            Goal: <strong>{goal?.title ?? "your own settings"}</strong>
          </h3>
          <button className="link-button" type="button" onClick={() => setLayout({ goalPicked: false })} aria-label="Change the goal">
            Change
          </button>
        </div>
      )}
      {goal ? (
        <p className="goal-summary">{goal.summary}</p>
      ) : (
        <p className="goal-summary">
          Now: {describeOutput(settings, formats.find((f) => f.id === settings.format)?.name ?? settings.format.toUpperCase())}. Pick a goal, or change these under
          More options.
        </p>
      )}
      <button
        className="more-toggle"
        type="button"
        aria-expanded={more}
        aria-controls="more-options"
        onClick={() => setLayout({ moreOptions: !more })}
      >
        More options
        <ChevronDown size={15} aria-hidden="true" className={more ? "is-open" : undefined} />
      </button>
    </section>
  );
}

/** Open the Convert tab's "More options" (from the empty state). */
export function showMoreOptions() {
  useLayout.getState().set({ moreOptions: true });
  useInspectorTab.getState().setTab("convert");
}
