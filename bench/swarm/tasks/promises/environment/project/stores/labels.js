// A disk that takes a moment. Its functions take a callback, and that stays so.
export class Labels {
  constructor(disk) {
    this.disk = disk;
  }

  load(id, callback) {
    this.disk.read(`label:${id}`, (error, text) => {
      if (error) return callback(error);
      callback(null, JSON.parse(text));
    });
  }

  save(id, label, callback) {
    this.disk.write(`label:${id}`, JSON.stringify(label), callback);
  }

  loadMany(ids, callback) {
    const found = [];
    let left = ids.length;
    if (left === 0) return callback(null, found);
    for (const id of ids) {
      this.load(id, (error, label) => {
        if (error) return callback(error);
        found.push(label);
        left -= 1;
        if (left === 0) callback(null, found);
      });
    }
  }

  update(id, change, callback) {
    this.load(id, (error, label) => {
      if (error) return callback(error);
      this.save(id, { ...label, ...change }, callback);
    });
  }
}
