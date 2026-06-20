import type { AudioEvent } from "./backend";

export class PcmPlayer {
  private context?: AudioContext;
  private node?: AudioWorkletNode;
  private ready?: Promise<void>;
  private playing = false;
  onEnded?: () => void;
  onSegment?: (index: number) => void;

  async init() {
    if (this.ready) return this.ready;
    this.context = new AudioContext({ sampleRate: 24000 });
    this.ready = this.context.audioWorklet.addModule("/pcm-worklet.js").then(() => {
      this.node = new AudioWorkletNode(this.context!, "pcm-queue");
      this.node.connect(this.context!.destination);
      this.node.port.onmessage = ({ data }) => {
        if (data?.type === "ended") { this.playing = false; this.onEnded?.(); }
        if (data?.type === "segment") this.onSegment?.(Number(data.index));
      };
    });
    return this.ready;
  }

  async play() { await this.init(); await this.context!.resume(); this.node!.port.postMessage({ type: "resume" }); this.playing = true; }
  pause() { this.node?.port.postMessage({ type: "pause" }); this.playing = false; }
  clear() { this.node?.port.postMessage({ type: "clear" }); }
  finish() { this.node?.port.postMessage({ type: "finish" }); }
  markSegment(index: number) { this.node?.port.postMessage({ type: "marker", index }); }
  setSpeed(speed: number) { this.node?.port.postMessage({ type: "speed", speed }); }
  get isPlaying() { return this.playing; }

  pushBase64(data: string) {
    const raw = atob(data);
    const bytes = new Uint8Array(raw.length);
    for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
    const pcm = new Int16Array(bytes.buffer);
    const floats = new Float32Array(pcm.length);
    for (let i = 0; i < pcm.length; i++) floats[i] = pcm[i] / 32768;
    this.node?.port.postMessage({ type: "push", samples: floats }, [floats.buffer]);
  }

  handle(event: AudioEvent) { if (event.kind === "audio" && event.data) this.pushBase64(event.data); }
}

export const player = new PcmPlayer();
