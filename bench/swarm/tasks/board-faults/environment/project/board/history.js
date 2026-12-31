export class History {
  constructor(first, most = 100) {
    this.states = [first];
    this.at = 0;
    this.most = most;
  }

  get now() {
    return this.states[this.at];
  }

  get canUndo() {
    return this.at > 0;
  }

  get canRedo() {
    return this.at < this.states.length - 1;
  }

  push(state) {
    if (state === this.now) return;
    this.states.splice(this.at + 1, 0, state);
    this.at += 1;
  }

  undo() {
    if (this.canUndo) this.at -= 1;
    return this.now;
  }

  redo() {
    if (this.canRedo) this.at += 1;
    return this.now;
  }
}
