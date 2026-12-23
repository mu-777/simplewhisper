// Microphone capture: mono, resampled to 16 kHz, posted in 100 ms Float32Array chunks.
class Capture extends AudioWorkletProcessor {
  constructor(options) {
    super();
    this.target = options.processorOptions?.targetRate ?? 16000;
    this.step = sampleRate / this.target; // input samples per output sample
    this.pos = 0; // fractional read position into the current input block
    this.prev = 0; // last input sample of the previous block (for interpolation)
    this.buf = new Float32Array(this.target / 10);
    this.n = 0;
  }

  push(v) {
    this.buf[this.n++] = v;
    if (this.n === this.buf.length) {
      this.port.postMessage(this.buf);
      this.buf = new Float32Array(this.buf.length);
      this.n = 0;
    }
  }

  process(inputs) {
    const ch = inputs[0];
    if (!ch || ch.length === 0) return true;
    const len = ch[0].length;
    const mono = new Float32Array(len);
    for (const c of ch) for (let i = 0; i < len; i++) mono[i] += c[i] / ch.length;
    if (this.step === 1) {
      for (let i = 0; i < len; i++) this.push(mono[i]);
      return true;
    }
    // Linear interpolation; position -1 is the previous block's last sample.
    while (this.pos < len) {
      const i = Math.floor(this.pos);
      const f = this.pos - i;
      const a = i === 0 ? this.prev : mono[i - 1];
      const b = mono[i];
      this.push(a + (b - a) * f);
      this.pos += this.step;
    }
    this.pos -= len;
    this.prev = mono[len - 1];
    return true;
  }
}
registerProcessor("capture", Capture);
