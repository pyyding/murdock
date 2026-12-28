<script setup lang="ts">
const total: number = 42
defineProps<{ name: string }>()
</script>

<template>
  <!-- What is owed. -->
  <InvoiceRow v-if="total > 0" :name="name" @click="open(total)">
    {{ name.toUpperCase() }}: {{ total }}
  </InvoiceRow>
</template>

<style scoped>
.row { color: red; }
</style>
