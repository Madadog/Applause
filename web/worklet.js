// The browser's audio thread: samples between it and the program's memory.
//
// The layout is `Ring` in crates/io/src/web/mod.rs: positions written and read,
// frames, channels, and where the samples are, four bytes each.
const [WROTE, READ, FRAMES, CHANNELS, DATA] = [0, 1, 2, 3, 4];

class Ring extends AudioWorkletProcessor {
  constructor({ processorOptions: { memory, ring } }) {
    super();
    this.memory = memory;
    this.ring = ring;
    this.running = true;
    this.port.onmessage = () => (this.running = false);
  }

  // Memory that has grown is another buffer.
  look() {
    const { buffer } = this.memory;
    if (this.head?.buffer !== buffer) {
      this.head = new Int32Array(buffer, this.ring, 5);
      this.frames = this.head[FRAMES] >>> 0;
      this.channels = this.head[CHANNELS] >>> 0;
      this.data = new Float32Array(
        buffer,
        this.head[DATA] >>> 0,
        this.frames * this.channels,
      );
    }
    return (Atomics.load(this.head, WROTE) - Atomics.load(this.head, READ)) >>> 0;
  }

  // Frame `n` of what is moved is this one of the ring.
  at(position, n) {
    return (((position >>> 0) + n) % this.frames) * this.channels;
  }

  moved(which, frames) {
    Atomics.add(this.head, which, frames);
    Atomics.notify(this.head, which);
  }
}

class Out extends Ring {
  process(_, [output]) {
    if (!this.running) return false;
    // What is not there yet stays silent, and is played next.
    const queued = this.look();
    const frames = Math.min(queued, output[0].length);
    const from = this.head[READ];
    for (let n = 0; n < frames; n++) {
      const at = this.at(from, n);
      for (let c = 0; c < output.length; c++) {
        output[c][n] = this.data[at + Math.min(c, this.channels - 1)];
      }
    }
    if (frames) this.moved(READ, frames);
    return true;
  }
}

class In extends Ring {
  process([input]) {
    if (!this.running) return false;
    // Nothing is connected for a moment as it is opened and closed.
    if (!input.length) return true;
    const room = this.look();
    const frames = Math.min(this.frames - room, input[0].length);
    const from = this.head[WROTE];
    for (let n = 0; n < frames; n++) {
      const at = this.at(from, n);
      for (let c = 0; c < this.channels; c++) {
        this.data[at + c] = input[Math.min(c, input.length - 1)][n];
      }
    }
    if (frames) this.moved(WROTE, frames);
    return true;
  }
}

registerProcessor('applause-out', Out);
registerProcessor('applause-in', In);
