import { Component } from "@angular/core";
import { users, type User } from "./lib";

@Component({
  selector: "app-a",
  template: `
    @for (user of users; track user.id) { <p class="card" (click)="pick(user)">{{ user.name | uppercase }} 日本</p> } @empty { <i></i> }
    @if (chosen; as own) { <b [title]="own.name">{{ own.id }}</b> } @else { <span *ngIf="users.length">x</span> }
  `,
})
export class A {
  users = users;
  chosen: User | null = null;
  pick(user: User) { this.chosen = user; }
}
