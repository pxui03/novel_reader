import type { AudioEngine } from "./types";

export class WebAudioEngine implements AudioEngine {
  private context?: AudioContext;
  private node?: AudioWorkletNode;
  private ready?: Promise<void>;
  onEnded?: () => void;
  onSegment?: (index: number) => void;

  private async init() {
    if (this.ready) return this.ready;
    this.context = new AudioContext({ sampleRate: 24000 });
    this.ready = this.context.audioWorklet.addModule("/pcm-worklet.js").then(() => {
      this.node = new AudioWorkletNode(this.context!, "pcm-queue");
      this.node.connect(this.context!.destination);
      this.node.port.onmessage = ({ data }) => {
        if (data?.type === "ended") this.onEnded?.();
        if (data?.type === "segment") this.onSegment?.(Number(data.index));
      };
    });
    return this.ready;
  }

  async play() {
    await this.init();
    await this.context!.resume();
    this.node!.port.postMessage({ type: "resume" });
  }

  async pause() { this.node?.port.postMessage({ type: "pause" }); }
  async clear() { this.node?.port.postMessage({ type: "clear" }); }
  async finish() { this.node?.port.postMessage({ type: "finish" }); }
  async markSegment(index: number) { this.node?.port.postMessage({ type: "marker", index }); }
  async setSpeed(speed: number) { this.node?.port.postMessage({ type: "speed", speed }); }

  async pushBase64(data: string) {
    const raw = atob(data);
    const bytes = new Uint8Array(raw.length);
    for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
    const pcm = new Int16Array(bytes.buffer);
    const floats = new Float32Array(pcm.length);
    for (let i = 0; i < pcm.length; i++) floats[i] = pcm[i] / 32768;
    this.node?.port.postMessage({ type: "push", samples: floats }, [floats.buffer]);
  }
}
