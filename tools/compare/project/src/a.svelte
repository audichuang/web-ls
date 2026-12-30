<script lang="ts">
  import Child from "./Child.svelte";
  import { users, type User } from "./lib";
  let count = $state(1);
  let twice = $derived(count * 2);
  function pick(user: User) { count = user.id; }
</script>

{#snippet extra(user: User)}<b>{user.name} 日本</b>{/snippet}
{#each users as user, i (user.id)}
  <Child {user} onselect={pick} {extra}>{i} {twice.toFixed()}</Child>
{:else}<p class="card">none</p>{/each}
{#if count > 1}<i class:card={count > 2} onclick={() => count++}>{count}</i>{/if}
{#await Promise.resolve(1) then value}{value}{/await}

<style>
  .card { color: red }
</style>
