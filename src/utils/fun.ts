export const SURPRISE_PROMPTS: readonly string[] = [
  "Summarize everything visible in the active window into 3 crisp bullet points.",
  "Inspect my screen and suggest 3 keyboard shortcuts that would speed up the app I'm currently using.",
  "List all currently open desktop windows and tell me which one is in focus.",
  "Read the visible text on screen and point out any typos or formatting glitches.",
  "Snap my active window to the left half of the screen.",
  "Check what interactive buttons and inputs are visible in the foreground window.",
  "Observe the current screen and draft a one-sentence status update of what I'm working on.",
  "Open a new browser tab and search for 'awesome Rust Tauri 2 projects'.",
  "Check my clipboard text (if any) and summarize what's in it.",
  "Take a quick look at my workspace and recommend one small thing to clean up.",
];

export const KONAMI_SEQUENCE: readonly string[] = [
  "ArrowUp",
  "ArrowUp",
  "ArrowDown",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "ArrowLeft",
  "ArrowRight",
  "b",
  "a",
];

export const CONFETTI_COLORS: readonly string[] = [
  "#38bdf8",
  "#818cf8",
  "#f472b6",
  "#34d399",
  "#fbbf24",
  "#fb7185",
  "#a78bfa",
];

/** Picks a random prompt idea, avoiding an immediate repeat of `current`. */
export function pickRandomPrompt(current?: string): string {
  const pool = SURPRISE_PROMPTS.filter((p) => p !== current?.trim());
  const list = pool.length > 0 ? pool : SURPRISE_PROMPTS;
  const idx = Math.floor(Math.random() * list.length);
  return list[idx];
}

export function computePilotRank(completedCount: number): {
  rank: string;
  nextAt: number | null;
} {
  if (completedCount >= 75) return { rank: "Stratosphere Legend", nextAt: null };
  if (completedCount >= 25) return { rank: "Wing-Suit Ace", nextAt: 75 };
  if (completedCount >= 10) return { rank: "Solo Skydiver", nextAt: 25 };
  if (completedCount >= 3) return { rank: "Tandem Jumper", nextAt: 10 };
  return { rank: "Trainee Parachutist", nextAt: 3 };
}

/** Rolls NdM dice string (e.g. "2d20", "1d6", "d100") in the browser. */
export function rollDiceNotation(spec = "1d6"): {
  count: number;
  sides: number;
  rolls: number[];
  total: number;
} | null {
  const m = spec.trim().toLowerCase().match(/^(\d*)d(\d+)$/);
  if (!m) return null;
  const count = m[1] ? Number(m[1]) : 1;
  const sides = Number(m[2]);
  if (count < 1 || count > 50 || sides < 2 || sides > 10000) return null;
  const rolls: number[] = [];
  let total = 0;
  for (let i = 0; i < count; i++) {
    const val = Math.floor(Math.random() * sides) + 1;
    rolls.push(val);
    total += val;
  }
  return { count, sides, rolls, total };
}
