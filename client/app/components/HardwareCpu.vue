<!-- The CPU as one piece of hardware (docs/api.md, 「The console face」): its model and threads,
     its use, clock, temperature and power, the chip as it physically stands, and its charts; its
     temperature held against the machine's CPU limit, which the button in its head sets. -->
<template>
  <MonitorCard title="CPU" :detail="detail">
    <template #actions>
      <HardwareCpuLimit :control="limit" />
    </template>

    <SkeletonStatus v-if="cpu === null" as="div" :label="$t('node.status.cpu_loading')" class="flex flex-col gap-4">
      <div class="flex flex-col gap-2">
        <SkeletonBar v-for="n in 5" :key="n" class="h-5 w-full" />
      </div>
      <SkeletonBar class="h-72 w-full rounded-none" />
    </SkeletonStatus>

    <template v-else>
      <HardwareMeters shares>
        <HardwareMeter :label="$t('node.label.usage')" :share="cpu.usage" percent />
        <HardwareMeter
          :label="$t('node.label.temperature')"
          :value="celsiusText($t, cpu.celsius)"
          :widest="celsiusText($t, CELSIUS_MOST)"
          :share="cpu.celsius === null ? null : cpu.celsius / 100"
          :heat="heat"
          :criteria="temperatureCriteria($t, limit.limit.value)"
          :tone="heatClasses(heat).text"
        />
        <HardwareMeter :label="$t('node.label.clock')" :value="mhzText($t, cpu.mhz)" :widest="mhzText($t, MHZ_MOST)" />
        <HardwareMeter v-if="cpu.peakMhz !== null" :label="$t('node.label.clock_peak')" :value="mhzText($t, cpu.peakMhz)" :widest="mhzText($t, MHZ_MOST)" />
        <HardwareMeter :label="$t('node.label.power')" :value="wattsText($t, cpu.watts)" :widest="wattsText($t, WATTS_MOST)" />
      </HardwareMeters>

      <HardwareChip v-if="cpu.chip !== null" :chip="cpu.chip" :limit="limit.limit.value?.celsius ?? null" />
    </template>

    <HardwareCharts :figures="figures" />
  </MonitorCard>
</template>

<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { CELSIUS_MOST, celsiusText, heatClasses, mhzText, percentValue, temperatureCriteria, temperatureHeat, UNREAD, wattsText } from "../domain/hardware";
import { countText } from "bmo-ui/app/domain/numbers";

import type { HardwareCpuLimit, HardwareFigure } from "../domain/hardware";
import type { CpuView } from "../domain/shapes";

const props = defineProps<{ cpu: CpuView | null; limit: HardwareCpuLimit }>();
const { t } = useI18n();

// The most a CPU's clock and package power run to, which their column is held to.
const MHZ_MOST = 9_999;
const WATTS_MOST = 999.9;

const heat = computed(() => temperatureHeat(props.cpu?.celsius ?? null, props.limit.limit.value?.celsius ?? null));

const detail = computed(() => (props.cpu === null ? null : `${props.cpu.chip?.label ?? props.cpu.model ?? t(UNREAD)} · ${t("node.label.threads", { n: countText(props.cpu.threadCount) })}`));

const figures = computed<HardwareFigure[]>(() => [
  { key: "cpu|use", label: t("node.label.usage"), format: percentValue, ceiling: 100 },
  { key: "cpu|temp", label: t("node.label.temperature"), format: (value) => celsiusText(t, value), ceiling: 100 },
  { key: "cpu|watts", label: t("node.label.power"), format: (value) => wattsText(t, value), ceiling: null },
  { key: "cpu|mhz", label: t("node.label.clock"), format: (value) => mhzText(t, value), ceiling: null },
]);
</script>
