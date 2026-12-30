import { Component, input, output, signal } from "@angular/core";
import { NgClass } from "@angular/common";
import { users, type User } from "./lib";

@Component({ selector: "app-child", template: "" })
export class ChildComponent {
  user = input.required<User>();
  size = input<"small" | "large">("small");
  select = output<User>();
}

@Component({
  selector: "app-b",
  imports: [NgClass, ChildComponent],
  template: `<¦`,
})
export class B {
  users = users;
  count = signal(1);
  chosen: User | null = null;
  pick(user: User) { this.chosen = user; }
  
}
