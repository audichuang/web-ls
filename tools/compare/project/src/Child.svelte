<script lang="ts">
  import type { Snippet } from "svelte";
  import type { User } from "./lib";

  interface Props {
    user: User;
    size?: "small" | "large";
    isActive?: boolean;
    onselect?: (user: User) => void;
    extra?: Snippet<[User]>;
    children?: Snippet;
  }
  let { user, size = "small", isActive = false, onselect, extra, children }: Props = $props();
</script>

<button class="row" class:active={isActive} onclick={() => onselect?.(user)}>
  {user.name} {size}
  {@render extra?.(user)}
  {@render children?.()}
</button>

<style>
  .row {
    color: red;
  }
  .active {
    font-weight: bold;
  }
</style>
