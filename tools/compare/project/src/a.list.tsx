import { createContext, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ChangeEvent, ComponentProps } from "react";
import Child from "./Child";
import { users, type User } from "./lib";

const Theme = createContext<{ dark: boolean }>({ dark: false });

function useUsers(query: string) {
  const [found, setFound] = useState<User[]>([]);
  useEffect(() => {
    setFound(users.filter((user) => user.name.includes(query)));
  }, [query]);
  return found;
}

function Table<T extends { id: number }>({ rows, render }: { rows: T[]; render: (row: T) => string }) {
  return <>{rows.map((row) => <p key={row.id}>{render(row)}</p>)}</>;
}

const Parts = {
  Title: ({ text, ...rest }: { text: string } & ComponentProps<"h2">) => <h2 {...rest}>{text} 日本</h2>,
};

export const List = ({ title }: { title: string }) => {
  const { dark } = useContext(Theme);
  const [query, setQuery] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const found = useUsers(query);
  const count = useMemo(() => found.length, [found]);
  const change = (event: ChangeEvent<HTMLInputElement>) => setQuery(event.target.value);
  return (
    <Theme.Provider value={{ dark: !dark }}>
      <Parts.Title text={title} className="card-title" hidden={count === 0} />
      <input ref={input} value={query} onChange={change} style={{ color: "red" }} />
      <ul className="card flex p-4">
        {found.map((user) => (
          <li key={user.id} data-id={user.id}>
            <Child user={user} size="large" onSelect={(chosen) => setQuery(chosen.name)}>
              {user.email ?? <i>none</i>}
            </Child>
          </li>
        ))}
      </ul>
      <Table rows={found} render={(row) => row.name} />
      <Child user={1} nope />
    </Theme.Provider>
  );
};
