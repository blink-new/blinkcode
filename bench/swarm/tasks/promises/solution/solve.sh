#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/stores/notes.js <<'END_OF_FILE'
export class Notes {
  constructor(disk) {
    this.disk = disk;
    this.last = new Map();
  }

  async load(id, { signal } = {}) {
    const text = await this.ask('read', [`note:${id}`], signal);
    try {
      return JSON.parse(text);
    } catch (error) {
      throw new Error(`note ${id} is damaged`, { cause: error });
    }
  }

  async save(id, note, { signal } = {}) {
    if (typeof note?.text !== 'string') throw new TypeError('text must be a string');
    await this.ask('write', [`note:${id}`, JSON.stringify(note)], signal);
  }

  loadMany(ids, options) {
    return Promise.all(Array.from(ids, (id) => this.load(id, options)));
  }

  update(id, change, options) {
    const work = async () => {
      const changed = { ...(await this.load(id, options)), ...change };
      await this.save(id, changed, options);
      return changed;
    };
    const before = this.last.get(id) ?? Promise.resolve();
    const now = before.then(work, work);
    this.last.set(id, now);
    const forget = () => {
      if (this.last.get(id) === now) this.last.delete(id);
    };
    now.then(forget, forget);
    return now;
  }

  ask(name, given, signal) {
    return new Promise((resolve, reject) => {
      signal?.throwIfAborted();
      const abort = () => reject(signal.reason);
      signal?.addEventListener('abort', abort, { once: true });
      this.disk[name](...given, (error, value) => {
        signal?.removeEventListener('abort', abort);
        if (error) reject(error);
        else resolve(value);
      });
    });
  }
}
END_OF_FILE
cat > /app/stores/tasks.js <<'END_OF_FILE'
export class Tasks {
  constructor(disk) {
    this.disk = disk;
    this.last = new Map();
  }

  async load(id, { signal } = {}) {
    const text = await this.ask('read', [`task:${id}`], signal);
    try {
      return JSON.parse(text);
    } catch (error) {
      throw new Error(`task ${id} is damaged`, { cause: error });
    }
  }

  async save(id, task, { signal } = {}) {
    if (typeof task?.title !== 'string') throw new TypeError('title must be a string');
    await this.ask('write', [`task:${id}`, JSON.stringify(task)], signal);
  }

  loadMany(ids, options) {
    return Promise.all(Array.from(ids, (id) => this.load(id, options)));
  }

  update(id, change, options) {
    const work = async () => {
      const changed = { ...(await this.load(id, options)), ...change };
      await this.save(id, changed, options);
      return changed;
    };
    const before = this.last.get(id) ?? Promise.resolve();
    const now = before.then(work, work);
    this.last.set(id, now);
    const forget = () => {
      if (this.last.get(id) === now) this.last.delete(id);
    };
    now.then(forget, forget);
    return now;
  }

  ask(name, given, signal) {
    return new Promise((resolve, reject) => {
      signal?.throwIfAborted();
      const abort = () => reject(signal.reason);
      signal?.addEventListener('abort', abort, { once: true });
      this.disk[name](...given, (error, value) => {
        signal?.removeEventListener('abort', abort);
        if (error) reject(error);
        else resolve(value);
      });
    });
  }
}
END_OF_FILE
cat > /app/stores/contacts.js <<'END_OF_FILE'
export class Contacts {
  constructor(disk) {
    this.disk = disk;
    this.last = new Map();
  }

  async load(id, { signal } = {}) {
    const text = await this.ask('read', [`contact:${id}`], signal);
    try {
      return JSON.parse(text);
    } catch (error) {
      throw new Error(`contact ${id} is damaged`, { cause: error });
    }
  }

  async save(id, contact, { signal } = {}) {
    if (typeof contact?.phone !== 'string') throw new TypeError('phone must be a string');
    await this.ask('write', [`contact:${id}`, JSON.stringify(contact)], signal);
  }

  loadMany(ids, options) {
    return Promise.all(Array.from(ids, (id) => this.load(id, options)));
  }

  update(id, change, options) {
    const work = async () => {
      const changed = { ...(await this.load(id, options)), ...change };
      await this.save(id, changed, options);
      return changed;
    };
    const before = this.last.get(id) ?? Promise.resolve();
    const now = before.then(work, work);
    this.last.set(id, now);
    const forget = () => {
      if (this.last.get(id) === now) this.last.delete(id);
    };
    now.then(forget, forget);
    return now;
  }

  ask(name, given, signal) {
    return new Promise((resolve, reject) => {
      signal?.throwIfAborted();
      const abort = () => reject(signal.reason);
      signal?.addEventListener('abort', abort, { once: true });
      this.disk[name](...given, (error, value) => {
        signal?.removeEventListener('abort', abort);
        if (error) reject(error);
        else resolve(value);
      });
    });
  }
}
END_OF_FILE
cat > /app/stores/albums.js <<'END_OF_FILE'
export class Albums {
  constructor(disk) {
    this.disk = disk;
    this.last = new Map();
  }

  async load(id, { signal } = {}) {
    const text = await this.ask('read', [`album:${id}`], signal);
    try {
      return JSON.parse(text);
    } catch (error) {
      throw new Error(`album ${id} is damaged`, { cause: error });
    }
  }

  async save(id, album, { signal } = {}) {
    if (typeof album?.artist !== 'string') throw new TypeError('artist must be a string');
    await this.ask('write', [`album:${id}`, JSON.stringify(album)], signal);
  }

  loadMany(ids, options) {
    return Promise.all(Array.from(ids, (id) => this.load(id, options)));
  }

  update(id, change, options) {
    const work = async () => {
      const changed = { ...(await this.load(id, options)), ...change };
      await this.save(id, changed, options);
      return changed;
    };
    const before = this.last.get(id) ?? Promise.resolve();
    const now = before.then(work, work);
    this.last.set(id, now);
    const forget = () => {
      if (this.last.get(id) === now) this.last.delete(id);
    };
    now.then(forget, forget);
    return now;
  }

  ask(name, given, signal) {
    return new Promise((resolve, reject) => {
      signal?.throwIfAborted();
      const abort = () => reject(signal.reason);
      signal?.addEventListener('abort', abort, { once: true });
      this.disk[name](...given, (error, value) => {
        signal?.removeEventListener('abort', abort);
        if (error) reject(error);
        else resolve(value);
      });
    });
  }
}
END_OF_FILE
cat > /app/stores/scores.js <<'END_OF_FILE'
export class Scores {
  constructor(disk) {
    this.disk = disk;
    this.last = new Map();
  }

  async load(id, { signal } = {}) {
    const text = await this.ask('read', [`score:${id}`], signal);
    try {
      return JSON.parse(text);
    } catch (error) {
      throw new Error(`score ${id} is damaged`, { cause: error });
    }
  }

  async save(id, score, { signal } = {}) {
    if (typeof score?.points !== 'number') throw new TypeError('points must be a number');
    await this.ask('write', [`score:${id}`, JSON.stringify(score)], signal);
  }

  loadMany(ids, options) {
    return Promise.all(Array.from(ids, (id) => this.load(id, options)));
  }

  update(id, change, options) {
    const work = async () => {
      const changed = { ...(await this.load(id, options)), ...change };
      await this.save(id, changed, options);
      return changed;
    };
    const before = this.last.get(id) ?? Promise.resolve();
    const now = before.then(work, work);
    this.last.set(id, now);
    const forget = () => {
      if (this.last.get(id) === now) this.last.delete(id);
    };
    now.then(forget, forget);
    return now;
  }

  ask(name, given, signal) {
    return new Promise((resolve, reject) => {
      signal?.throwIfAborted();
      const abort = () => reject(signal.reason);
      signal?.addEventListener('abort', abort, { once: true });
      this.disk[name](...given, (error, value) => {
        signal?.removeEventListener('abort', abort);
        if (error) reject(error);
        else resolve(value);
      });
    });
  }
}
END_OF_FILE
cat > /app/stores/labels.js <<'END_OF_FILE'
export class Labels {
  constructor(disk) {
    this.disk = disk;
    this.last = new Map();
  }

  async load(id, { signal } = {}) {
    const text = await this.ask('read', [`label:${id}`], signal);
    try {
      return JSON.parse(text);
    } catch (error) {
      throw new Error(`label ${id} is damaged`, { cause: error });
    }
  }

  async save(id, label, { signal } = {}) {
    if (typeof label?.color !== 'string') throw new TypeError('color must be a string');
    await this.ask('write', [`label:${id}`, JSON.stringify(label)], signal);
  }

  loadMany(ids, options) {
    return Promise.all(Array.from(ids, (id) => this.load(id, options)));
  }

  update(id, change, options) {
    const work = async () => {
      const changed = { ...(await this.load(id, options)), ...change };
      await this.save(id, changed, options);
      return changed;
    };
    const before = this.last.get(id) ?? Promise.resolve();
    const now = before.then(work, work);
    this.last.set(id, now);
    const forget = () => {
      if (this.last.get(id) === now) this.last.delete(id);
    };
    now.then(forget, forget);
    return now;
  }

  ask(name, given, signal) {
    return new Promise((resolve, reject) => {
      signal?.throwIfAborted();
      const abort = () => reject(signal.reason);
      signal?.addEventListener('abort', abort, { once: true });
      this.disk[name](...given, (error, value) => {
        signal?.removeEventListener('abort', abort);
        if (error) reject(error);
        else resolve(value);
      });
    });
  }
}
END_OF_FILE
