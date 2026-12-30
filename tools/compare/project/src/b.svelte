<script lang="ts">
  import Child from "./Child.svelte";
  import { users, type User } from "./lib";
  let count = $state(1);
  const pick = (user: User) => user.id;
  
</script>

<¦
