import { useState, type ReactNode } from "react";
import type { User } from "./lib";

interface Props {
  /** Who is shown. */
  user: User;
  size?: "small" | "large";
  onSelect?: (user: User) => void;
  children?: ReactNode;
}

/** A row with one user. */
export function Child({ user, size = "small", onSelect, children }: Props) {
  const [isOpen, setOpen] = useState(false);
  return (
    <div className={`row ${size}`} onClick={() => onSelect?.(user)}>
      <button type="button" aria-expanded={isOpen} onClick={() => setOpen(!isOpen)}>{user.name}</button>
      {isOpen && children}
    </div>
  );
}

export default Child;
