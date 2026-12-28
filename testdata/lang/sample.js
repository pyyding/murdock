'use strict';
import fs from 'node:fs';
const path = require('path');

export const VERSION = '1.0.0';
let counter = 0;

function* ids() { yield counter++; }

export function read(file) {
  return fs.readFileSync(path.join(__dirname, file), 'utf8');
}

class Cache {
  #items = new Map();
  get(key) { return this.#items.get(key); }
  static create() { return new Cache(); }
}

const api = {
  fetch: async (url) => (await fetch(url)).json(),
  done: function () { return /re+gex/g.test('x'); },
};

if (read('a') !== VERSION && counter >= 2) { console.log(`n=${counter}`); }
