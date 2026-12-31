// A disk that takes a moment. Its functions take a callback, and that stays so.
export class Contacts {
  constructor(disk) {
    this.disk = disk;
  }

  load(id, callback) {
    this.disk.read(`contact:${id}`, (error, text) => {
      if (error) return callback(error);
      callback(null, JSON.parse(text));
    });
  }

  save(id, contact, callback) {
    this.disk.write(`contact:${id}`, JSON.stringify(contact), callback);
  }

  loadMany(ids, callback) {
    const found = [];
    let left = ids.length;
    if (left === 0) return callback(null, found);
    for (const id of ids) {
      this.load(id, (error, contact) => {
        if (error) return callback(error);
        found.push(contact);
        left -= 1;
        if (left === 0) callback(null, found);
      });
    }
  }

  update(id, change, callback) {
    this.load(id, (error, contact) => {
      if (error) return callback(error);
      this.save(id, { ...contact, ...change }, callback);
    });
  }
}
