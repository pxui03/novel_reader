// Small WSOLA-style time stretcher for 24 kHz mono speech.
// It keeps frame pitch stable while changing how quickly overlapping frames advance.
class PcmQueueProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.input = [];
    this.output = [];
    this.read = 0;
    this.analysisPos = 0;
    this.speed = 1;
    this.paused = false;
    this.window = 1024;
    this.overlap = 256;
    this.synthesisHop = this.window - this.overlap;
    this.search = 96;
    this.previousTail = null;
    this.ending = false;
    this.endedNotified = false;
    this.totalInput = 0;
    this.inputBase = 0;
    this.markers = [];
    this.port.onmessage = ({ data }) => {
      if (data.type === "push") {
        const samples = new Float32Array(data.samples);
        for (let i = 0; i < samples.length; i++) this.input.push(samples[i]);
        this.totalInput += samples.length;
      }
      if (data.type === "marker") this.markers.push({ position: this.totalInput, index: data.index });
      if (data.type === "clear") this.reset();
      if (data.type === "finish") {
        for (let i = 0; i < this.window + this.search; i++) this.input.push(0);
        this.ending = true; this.endedNotified = false;
      }
      if (data.type === "pause") this.paused = true;
      if (data.type === "resume") this.paused = false;
      if (data.type === "speed") this.speed = Math.max(.75, Math.min(2, data.speed));
    };
  }

  reset() {
    this.input = []; this.output = []; this.read = 0; this.analysisPos = 0; this.previousTail = null; this.ending = false; this.endedNotified = false; this.totalInput = 0; this.inputBase = 0; this.markers = [];
  }

  emitMarkers(position) {
    while (this.markers.length && this.markers[0].position <= position) {
      const marker = this.markers.shift();
      this.port.postMessage({ type: "segment", index: marker.index });
    }
  }

  bestFrameStart(expected) {
    if (!this.previousTail) return Math.max(0, Math.floor(expected));
    let best = Math.max(0, Math.floor(expected));
    let bestScore = -Infinity;
    const from = Math.max(0, best - this.search);
    const to = Math.min(this.input.length - this.window, best + this.search);
    for (let candidate = from; candidate <= to; candidate += 4) {
      let score = 0;
      for (let i = 0; i < this.overlap; i += 4) score += this.previousTail[i] * this.input[candidate + i];
      if (score > bestScore) { bestScore = score; best = candidate; }
    }
    return best;
  }

  generateFrame() {
    const expected = this.analysisPos;
    if (this.input.length < expected + this.window + this.search) return false;
    const start = this.bestFrameStart(expected);
    this.emitMarkers(this.inputBase + start);
    if (!this.previousTail) {
      for (let i = 0; i < this.synthesisHop; i++) this.output.push(this.input[start + i]);
    } else {
      for (let i = 0; i < this.overlap; i++) {
        const mix = i / this.overlap;
        this.output.push(this.previousTail[i] * (1 - mix) + this.input[start + i] * mix);
      }
      for (let i = this.overlap; i < this.synthesisHop; i++) this.output.push(this.input[start + i]);
    }
    this.previousTail = new Float32Array(this.overlap);
    for (let i = 0; i < this.overlap; i++) this.previousTail[i] = this.input[start + this.synthesisHop + i];
    this.analysisPos = start + this.synthesisHop * this.speed;

    if (this.analysisPos > 8192) {
      const discard = Math.floor(this.analysisPos) - this.window;
      this.input.splice(0, discard);
      this.inputBase += discard;
      this.analysisPos -= discard;
    }
    return true;
  }

  next() {
    if (this.read >= this.output.length) {
      this.output = []; this.read = 0;
      if (!this.generateFrame()) {
        if (this.ending && !this.endedNotified) { this.endedNotified = true; this.port.postMessage({ type: "ended" }); }
        return 0;
      }
    }
    return this.output[this.read++] || 0;
  }

  process(_, outputs) {
    const out = outputs[0][0];
    if (this.paused) { out.fill(0); return true; }
    for (let i = 0; i < out.length; i++) out[i] = this.next();
    return true;
  }
}
registerProcessor("pcm-queue", PcmQueueProcessor);
