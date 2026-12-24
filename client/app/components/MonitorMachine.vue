<!-- One machine's full monitor, what the console's screen of one machine draws of this service (`docs/api.md`, 「The
     console face」): this machine as `local`, a node by its own name. A node the monitor does not read, or a machine the
     node service no longer knows, asks for no reading and stands one line in the cards' place. A personal node's
     system card names its owner. -->
<template>
  <div class="flex flex-col gap-4">
    <p v-if="unmonitored !== null" class="text-sm text-muted" data-node-unmonitored>{{ unmonitored }}</p>
    <HardwareMonitor v-else-if="known" :key="machine" :url="machineHardwareUrl(machine)" :history-url="machineHistoryUrl(machine)" :live-url="machineLiveUrl(machine)" :owner="owner" :owner-loading="owner !== null && ownerWaiting" :owner-failed="ownerError !== null" @read="named" />
    <NodeName v-if="editable !== null" :node="editable" @saved="(next: MonitorNode) => void changed(next)" />
    <NodeOwnership v-if="editable !== null" :node="editable" :label="nodeLabel" @saved="(next: MonitorNode) => void changed(next)" />
    <NodeRemoval v-if="removable !== null" :node="removable" :label="nodeLabel" @removed="void removed()" />
  </div>
</template>

<script setup lang="ts">
import { useI18n } from "vue-i18n";

import { LOCAL_MACHINE, machineHardwareUrl, machineHistoryUrl, machineLiveUrl, machineName } from "../domain/hardware";

import { machineOwnerText, useAdministrator, useNodes, useOwnerNames } from "../domain/nodes";

import type { MachineHardware, MonitorNode } from "../domain/shapes";

const { t } = useI18n();
const props = defineProps<{ item: string }>();

const machine = computed<string>(() => props.item || LOCAL_MACHINE);

const { nodes, status: nodesStatus, refresh } = useNodes();
const node = computed<MonitorNode | null>(() => (machine.value === LOCAL_MACHINE ? null : (nodes.value.find((one) => one.name === machine.value) ?? null)));

// The last reading that came back stays while a later asking fails, so a name once read stays too. A machine the node
// service answers it does not know is told apart, and its node is read again to learn whether it is still monitored.
const last = ref<MachineHardware | null>(null);
const failed = ref(false);
const missing = ref(false);
const unread = computed(() => node.value?.monitored === false);
const kind = computed<MachineHardware["kind"]>(() => last.value?.kind ?? node.value?.kind ?? (machine.value === LOCAL_MACHINE ? "local" : "ssh"));
const name = computed(() => (unread.value || missing.value ? (node.value?.label ?? machine.value) : machineName(t, { label: null, kind: kind.value }, last.value, failed.value)));
const nodeLabel = computed(() => name.value ?? node.value?.label ?? machine.value);

// A personal node's owner, in the words its tile names it by.
const { names: ownerNames, waiting: ownerWaiting, error: ownerError } = useOwnerNames();
const owner = computed(() => machineOwnerText(t, ownerNames.value, node.value?.account ?? null));

// A node's reading is asked only once the node list has said whether it is a machine at all: a node not monitored is
// none. The list read again later leaves the cards standing.
const listRead = ref(false);
const known = computed(() => machine.value === LOCAL_MACHINE || listRead.value);

watch(nodesStatus, (now) => {
  if (now === "success" || now === "error") listRead.value = true;
}, { immediate: true });

// The line standing in the cards' place: a node not monitored, always a personal one, is never read, and a machine the
// node service no longer knows is none. Until the node list has been read again, a machine that went missing waits for
// it rather than guessing which it is.
const unmonitored = computed<string | null>(() => {
  if (unread.value) return t("node.message.personal_unmonitored");
  if (!missing.value) return null;

  return nodesStatus.value === "pending" ? "" : t("node.error.no_machine");
});

watch(machine, () => {
  last.value = null;
  failed.value = false;
  missing.value = false;
});

function named(reading: MachineHardware | null, didFail: boolean, gone: boolean): void {
  if (reading !== null) last.value = reading;
  failed.value = didFail;

  if (gone && !missing.value) {
    missing.value = true;
    void refresh();
  }
}

// A node of the list, not this machine, may have its name and ownership set and be taken off the list by the
// administrator, at the foot of its own screen.
const administrator = useAdministrator();
const editable = computed<MonitorNode | null>(() => (administrator.value ? node.value : null));
const removable = computed<MonitorNode | null>(() => (editable.value !== null && !editable.value.thisMachine ? editable.value : null));
const router = useRouter();

async function changed(next: MonitorNode): Promise<void> {
  // A node monitored again is a machine again, so its reading is asked afresh.
  if (next.monitored) missing.value = false;
  // The title is the last reading's label, which takes the saved one without waiting for the next reading.
  if (last.value !== null) last.value = { ...last.value, label: next.label };
  await refresh();
}

async function removed(): Promise<void> {
  await refresh();
  await router.push("/monitor");
}
</script>
