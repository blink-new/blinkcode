// A disk that takes a moment. Its functions take a callback, and that stays so.
export class Scores {
  constructor(disk) {
    this.disk = disk;
  }

  load(id, callback) {
    this.disk.read(`score:${id}`, (error, text) => {
      if (error) return callback(error);
      callback(null, JSON.parse(text));
    });
  }

  save(id, score, callback) {
    this.disk.write(`score:${id}`, JSON.stringify(score), callback);
  }

  loadMany(ids, callback) {
    const found = [];
    let left = ids.length;
    if (left === 0) return callback(null, found);
    for (const id of ids) {
      this.load(id, (error, score) => {
        if (error) return callback(error);
        found.push(score);
        left -= 1;
        if (left === 0) callback(null, found);
      });
    }
  }

  update(id, change, callback) {
    this.load(id, (error, score) => {
      if (error) return callback(error);
      this.save(id, { ...score, ...change }, callback);
    });
  }
}
