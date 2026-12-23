class Tap extends AudioWorkletProcessor {
  constructor() { super(); this.buf = new Float32Array(512); this.n = 0; }
  process([input]) {
    const x = input[0];
    if (x) for (const v of x) {
      this.buf[this.n++] = v;
      if (this.n === 512) { this.port.postMessage(this.buf); this.buf = new Float32Array(512); this.n = 0; }
    }
    return true;
  }
}
registerProcessor('tap', Tap);
