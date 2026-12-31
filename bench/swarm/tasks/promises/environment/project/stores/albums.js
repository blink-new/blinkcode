// A disk that takes a moment. Its functions take a callback, and that stays so.
export class Albums {
  constructor(disk) {
    this.disk = disk;
  }

  load(id, callback) {
    this.disk.read(`album:${id}`, (error, text) => {
      if (error) return callback(error);
      callback(null, JSON.parse(text));
    });
  }

  save(id, album, callback) {
    this.disk.write(`album:${id}`, JSON.stringify(album), callback);
  }

  loadMany(ids, callback) {
    const found = [];
    let left = ids.length;
    if (left === 0) return callback(null, found);
    for (const id of ids) {
      this.load(id, (error, album) => {
        if (error) return callback(error);
        found.push(album);
        left -= 1;
        if (left === 0) callback(null, found);
      });
    }
  }

  update(id, change, callback) {
    this.load(id, (error, album) => {
      if (error) return callback(error);
      this.save(id, { ...album, ...change }, callback);
    });
  }
}
