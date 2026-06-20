import { addPluginListener, invoke } from "@tauri-apps/api/core";
import type { AudioEngine } from "./types";

type NativeEvent = { index?: number };

export interface NativeAudioBridge {
  command(command: string, payload?: Record<string, unknown>): Promise<void>;
  listen(event: string, handler: (payload: unknown) => void): Promise<() => void>;
}

const tauriAudioBridge: NativeAudioBridge = {
  command: (command, payload) => invoke<void>(`plugin:mimoPlatform|${command}`, payload),
  listen: async (event, handler) => {
    const listener = await addPluginListener("mimoPlatform", event, handler);
    return () => { void listener.unregister(); };
  },
};

export class AndroidAudioEngine implements AudioEngine {
  onSegment?: (index: number) => void;
  onEnded?: () => void;
  private readonly ready: Promise<void>;
  private commandQueue: Promise<void> = Promise.resolve();

  constructor(private readonly bridge: NativeAudioBridge = tauriAudioBridge) {
    this.ready = Promise.all([
      bridge.listen("segmentChanged", payload => {
        const index = Number((payload as NativeEvent).index);
        if (Number.isInteger(index)) this.onSegment?.(index);
      }),
      bridge.listen("playbackEnded", () => this.onEnded?.()),
    ]).then(() => undefined);
  }

  private command(command: string, payload?: Record<string, unknown>) {
    const operation = this.commandQueue.then(async () => {
      await this.ready;
      await this.bridge.command(command, payload);
    });
    this.commandQueue = operation.catch(() => undefined);
    return operation;
  }

  play() { return this.command("audioPlay"); }
  pause() { return this.command("audioPause"); }
  clear() { return this.command("audioClear"); }
  pushBase64(data: string) { return this.command("audioPushBase64", { data }); }
  markSegment(index: number) { return this.command("audioMarkSegment", { index }); }
  finish() { return this.command("audioFinish"); }
  setSpeed(speed: number) { return this.command("audioSetSpeed", { speed }); }
}
