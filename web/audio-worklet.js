// SPDX-License-Identifier: MIT
// The game's sound: interleaved stereo samples posted by the player, played from a queue. Little
// queued: silence until there is more; much queued (the tab was in the background): the oldest
// is dropped.
class GameSound extends AudioWorkletProcessor {
  constructor() {
    super();
    this.chunks = [];
    this.at = 0;
    this.queued = 0;
    this.port.onmessage = (e) => {
      this.chunks.push(e.data);
      this.queued += e.data.length / 2;
      while (this.queued > sampleRate * 0.25 && this.chunks.length > 1) {
        const old = this.chunks.shift();
        this.queued -= (old.length - this.at) / 2;
        this.at = 0;
      }
    };
  }

  process(_inputs, outputs) {
    const [l, r] = outputs[0];
    for (let i = 0; i < l.length; i++) {
      const c = this.chunks[0];
      if (!c) {
        l[i] = 0;
        if (r) r[i] = 0;
        continue;
      }
      l[i] = c[this.at];
      if (r) r[i] = c[this.at + 1];
      this.at += 2;
      this.queued -= 1;
      if (this.at >= c.length) {
        this.chunks.shift();
        this.at = 0;
      }
    }
    return true;
  }
}
registerProcessor('game-sound', GameSound);
