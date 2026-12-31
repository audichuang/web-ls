import { useState } from "react";
import Child from "./Child";
import { greet, users } from "./lib";

/**
 * @typedef {{ title: string, limit?: number }} Props
 * @param {Props} props
 */
export function Page({ title, limit = 10 }) {
  const [chosen, setChosen] = useState(/** @type {import("./lib").User | null} */ (null));
  return (
    <main className="card" title={title}>
      {users.slice(0, limit).map((user) => (
        <Child key={user.id} user={user} onSelect={setChosen} />
      ))}
      {chosen ? <b>{greet(chosen)} {chosen.nope}</b> : null}
    </main>
  );
}
