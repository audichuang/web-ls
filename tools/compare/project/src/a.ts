import { greet, users, type User } from "./lib";

export class Shop<T extends User> {
  #items = new Map<number, T>();
  add(item: T) {
    this.#items.set(item.id, item);
    return `日本 ${greet(item)}`;
  }
}
const el = document.querySelector(".card")!;
el.classList.add("card-title");
for (const user of users) new Shop().add(user);
