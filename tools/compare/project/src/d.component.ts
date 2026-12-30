import { UpperCasePipe } from "@angular/common";
import { Component, input, output } from "@angular/core";
import { users, type User } from "./lib";

@Component({
  selector: "app-row",
  template: `<button class="row" (click)="select.emit(user())">{{ user().name }} {{ size() }}</button>`,
  styles: `
    .row {
      color: red;
    }
  `,
})
export class RowComponent {
  user = input.required<User>();
  size = input<"small" | "large">("small");
  select = output<User>();
}

@Component({
  selector: "app-d",
  imports: [UpperCasePipe, RowComponent],
  templateUrl: "./d.component.html",
})
export class DComponent {
  users = users;
  chosen: User | null = null;
  pick(user: User) {
    this.chosen = user;
  }
  search(text: string) {
    return this.users.filter((user) => user.name.includes(text));
  }
}
