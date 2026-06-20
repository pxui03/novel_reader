import { AndroidAudioEngine } from "./audio/android-audio";
import type { AudioEngine } from "./audio/types";
import { WebAudioEngine } from "./audio/web-audio";

export const player: AudioEngine = /Android/i.test(navigator.userAgent)
  ? new AndroidAudioEngine()
  : new WebAudioEngine();
