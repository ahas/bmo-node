<!-- The guide a hardware chart stands on a hovered or touched instant: a rule across the drawing at
     that place, and the words for it above, turned to the other side past the middle. -->
<template>
  <div class="pointer-events-none absolute inset-y-0 w-px bg-(--ui-border-accented)" :style="{ left: `${place}%` }" />
  <div
    class="pointer-events-none absolute bottom-full z-10 mb-1 rounded-md bg-inverted px-2 py-1 text-sm whitespace-nowrap text-inverted tabular-nums"
    :class="place > 50 ? '-translate-x-full' : ''"
    :style="{ left: `${place}%` }"
  >
    {{ text }}
  </div>
</template>

<script setup lang="ts">
defineProps<{
  // Where across the drawing it stands, as a percent.
  place: number;
  text: string;
}>();
</script>
