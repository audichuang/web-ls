/** A person who can sign in. */
export interface User {
  id: number;
  name: string;
  /** Not every user has one. */
  email?: string;
}

/** Says hello. */
export function greet(user: User): string {
  return `Hello, ${user.name}`;
}

export const users: User[] = [{ id: 1, name: "Ada" }];
