export class Attention {
  private over = false;
  private until = 0;
  private release = Infinity;
  private ignoreUntil = 0;
  private lastEntry = -Infinity;
  private rapid = 0;
  private measured = 0;
  private curious = false;

  enter(now: number) {
    if (this.over) return;
    this.over = true;
    const interval = now - this.lastEntry;
    this.lastEntry = now;
    if (now < this.ignoreUntil) {
      if (this.curious) this.ignoreUntil = Math.max(this.ignoreUntil, now + 1800);
      return;
    }
    this.rapid = interval < 500 ? this.rapid + 1 : 0;
    this.measured = interval >= 500 && interval <= 2400 ? this.measured + 1 : 0;
    if (this.measured >= 2) {
      this.rest(now, false);
      return;
    }
    if (!this.until) this.until = now + 5000;
    this.release = Infinity;
  }

  leave(now: number) {
    if (!this.over) return;
    this.over = false;
    this.release = now + (this.rapid || this.measured ? 2000 : 950);
  }

  private rest(now: number, curious: boolean) {
    this.until = 0;
    this.ignoreUntil = now + 6000;
    this.curious = curious;
    this.rapid = this.measured = 0;
    this.lastEntry = -Infinity;
  }

  watching(now: number) {
    if (this.until && now >= this.until) this.rest(now, this.rapid >= 2);
    if (!this.over && now >= this.release) this.until = 0;
    if (this.curious && now >= this.ignoreUntil) {
      this.curious = false;
      if (this.over) this.until = now + 5000;
    }
    return this.until > now;
  }
}
