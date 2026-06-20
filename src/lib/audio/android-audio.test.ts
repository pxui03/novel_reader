import { describe, expect, it, vi } from "vitest";
import { AndroidAudioEngine, type NativeAudioBridge } from "./android-audio";

describe("AndroidAudioEngine", () => {
  it("preserves queue command order and forwards segment events", async () => {
    const calls: Array<{ command: string; payload?: Record<string, unknown> }> = [];
    const listeners = new Map<string, (payload: unknown) => void>();
    const bridge: NativeAudioBridge = {
      command: async (command, payload) => {
        if (command === "audioMarkSegment") await new Promise(resolve => setTimeout(resolve, 15));
        calls.push({ command, payload });
      },
      listen: async (event, handler) => {
        listeners.set(event, handler);
        return () => {};
      },
    };
    const engine = new AndroidAudioEngine(bridge);
    const onSegment = vi.fn();
    engine.onSegment = onSegment;

    void engine.markSegment(3);
    void engine.pushBase64("AQI=");
    await engine.finish();
    listeners.get("segmentChanged")?.({ index: 3 });

    expect(calls).toEqual([
      { command: "audioMarkSegment", payload: { index: 3 } },
      { command: "audioPushBase64", payload: { data: "AQI=" } },
      { command: "audioFinish", payload: undefined },
    ]);
    expect(onSegment).toHaveBeenCalledWith(3);
  });
});
