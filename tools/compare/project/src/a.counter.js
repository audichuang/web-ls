import { greet, users } from "./lib";

/** @param {string} name */
export const find = (name) => users.find((user) => user.name === name);

export class Counter {
  /** @type {Map<string, number>} */
  counts = new Map();
  add(name, by = 1) {
    this.counts.set(name, (this.counts.get(name) ?? 0) + by);
    return `日本 ${this.counts.size}`;
  }
}
const own = find("Ada");
if (own) greet(own);
new Counter().add("Ada").nope;
