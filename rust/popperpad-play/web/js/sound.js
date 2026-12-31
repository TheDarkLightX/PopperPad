// One soft drop of water for each verified event. Off until somebody turns it on.
import { store } from "./dom.js";

let air = null;

export const soundOn = () => store.get("sound") === "on";

export function plip(big = false) {
  if (!soundOn() || document.hidden) return;
  try {
    air ??= new AudioContext();
    if (air.state === "suspended") void air.resume();
    const start = air.currentTime + 0.01;
    for (const [i, pitch] of (big ? [392, 523, 659] : [560]).entries()) {
      const tone = air.createOscillator(),
        loud = air.createGain(),
        at = start + i * 0.16;
      tone.type = "sine";
      tone.frequency.setValueAtTime(pitch * 1.5, at);
      tone.frequency.exponentialRampToValueAtTime(pitch, at + 0.09);
      loud.gain.setValueAtTime(0.0001, at);
      loud.gain.exponentialRampToValueAtTime(0.06, at + 0.012); // quiet: about a tenth of full volume
      loud.gain.exponentialRampToValueAtTime(0.0001, at + 0.5);
      tone.connect(loud).connect(air.destination);
      tone.start(at);
      tone.stop(at + 0.55);
    }
  } catch {
    /* no sound on this computer */
  }
}
