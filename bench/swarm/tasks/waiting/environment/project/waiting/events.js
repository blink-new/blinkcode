export class Emitter {
  on(name, call) {
    throw new Error('not implemented');
  }

  once(name, call) {
    throw new Error('not implemented');
  }

  off(name, call) {
    throw new Error('not implemented');
  }

  emit(name, ...values) {
    throw new Error('not implemented');
  }

  wait(name, { signal } = {}) {
    throw new Error('not implemented');
  }

  count(name) {
    throw new Error('not implemented');
  }
}
