<script lang="ts">
  let { total = 42 }: { total: number } = $props();
</script>

<!-- What is owed. -->
{#if total > 0}
  <button onclick={() => total--}>pay {total}</button>
{:else}
  <InvoiceDone name="acme" />
{/if}

<style>
  button { color: red; }
</style>
