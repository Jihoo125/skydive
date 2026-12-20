export type ChimeKind = "approval" | "question" | "completed" | "error";

/**
 * Synthesizes a subtle, non-intrusive Web Audio attention chime (zero external audio files).
 * Safely no-ops in headless or restricted browser contexts where AudioContext is unavailable.
 */
export function playAttentionChime(kind: ChimeKind): void {
  if (typeof window === "undefined") return;
  const AudioCtx =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!AudioCtx) return;

  try {
    const ctx = new AudioCtx();
    const now = ctx.currentTime;
    const notes: Array<[number, number, number]> =
      kind === "completed"
        ? [
            [523.25, 0, 0.11], // C5
            [659.25, 0.1, 0.16], // E5
          ]
        : kind === "approval"
        ? [
            [587.33, 0, 0.11], // D5
            [440.0, 0.12, 0.15], // A4
          ]
        : kind === "question"
        ? [
            [493.88, 0, 0.1], // B4
            [659.25, 0.11, 0.14], // E5
          ]
        : [[261.63, 0, 0.18]]; // C4 soft error

    for (const [freq, offset, dur] of notes) {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = "sine";
      osc.frequency.setValueAtTime(freq, now + offset);
      gain.gain.setValueAtTime(0.0001, now + offset);
      gain.gain.exponentialRampToValueAtTime(0.055, now + offset + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + offset + dur);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now + offset);
      osc.stop(now + offset + dur + 0.02);
    }

    window.setTimeout(() => {
      void ctx.close().catch(() => {});
    }, 500);
  } catch {
    // Ignore audio context autoplay/platform errors silently
  }
}

/** Plays a cheerful 4-note ascending synth arpeggio for confetti / Easter-egg moments. */
export function playCelebrationFanfare(): void {
  if (typeof window === "undefined") return;
  const AudioCtx =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!AudioCtx) return;

  try {
    const ctx = new AudioCtx();
    const now = ctx.currentTime;
    const notes: Array<[number, number, number]> = [
      [523.25, 0.0, 0.1], // C5
      [659.25, 0.08, 0.1], // E5
      [783.99, 0.16, 0.11], // G5
      [1046.5, 0.25, 0.24], // C6
    ];
    for (const [freq, offset, dur] of notes) {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = "triangle";
      osc.frequency.setValueAtTime(freq, now + offset);
      gain.gain.setValueAtTime(0.0001, now + offset);
      gain.gain.exponentialRampToValueAtTime(0.06, now + offset + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + offset + dur);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now + offset);
      osc.stop(now + offset + dur + 0.03);
    }
    window.setTimeout(() => {
      void ctx.close().catch(() => {});
    }, 700);
  } catch {
    // Ignore silently
  }
}

/** Plays a crisp, playful tactile blip when rolling "Surprise Me!" dice. */
export function playDiceRollBlip(): void {
  if (typeof window === "undefined") return;
  const AudioCtx =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!AudioCtx) return;

  try {
    const ctx = new AudioCtx();
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(420, now);
    osc.frequency.exponentialRampToValueAtTime(760, now + 0.07);
    gain.gain.setValueAtTime(0.0001, now);
    gain.gain.exponentialRampToValueAtTime(0.045, now + 0.015);
    gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.09);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + 0.1);
    window.setTimeout(() => {
      void ctx.close().catch(() => {});
    }, 250);
  } catch {
    // Ignore silently
  }
}
