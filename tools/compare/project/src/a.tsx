import { users } from "./lib";

export const List = ({ title }: { title: string }) => (
  <ul className="card flex p-4">
    {users.map((user) => <li key={user.id}>{user.name} {title}</li>)}
  </ul>
);
