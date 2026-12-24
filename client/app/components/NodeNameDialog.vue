<template>
  <!-- A node's name as the administrator sets it (docs/api.md, 「The console face」): one line sent to the node service,
       whose refusal stands under the field with the name kept as written. -->
  <SettingsDialog v-model:open="open" :title="$t('node.title.name_change', { name: props.node.label })" :dirty="changes">
    <UForm id="node-name-form" :state="form" class="flex flex-col gap-4" @submit="submit">
      <UFormField :label="$t('node.label.node_name')" name="label" :error="failure || undefined">
        <UInput v-model="form.label" :maxlength="NODE_NAME_MOST" class="w-full" autofocus data-node-name-input />
        <template #error="{ error }">
          <span data-node-name-refusal>{{ error }}</span>
        </template>
      </UFormField>
    </UForm>

    <template #footer="{ close }">
      <UButton color="neutral" variant="ghost" :label="$t('common.action.cancel')" @click="close()" />
      <UButton type="submit" form="node-name-form" :label="$t('common.action.save')" :loading="busy" :disabled="busy || !savable" data-node-name-save />
    </template>
  </SettingsDialog>
</template>

<script setup lang="ts">
import { labelNode } from "../domain/calls";
import { useI18n } from "vue-i18n";
import { failureText } from "bmo-ui/app/domain/errors";
import { useOpenedWith } from "bmo-ui/app/domain/form-save";

import { NODE_NAME_MOST, nodeNameFits } from "../domain/shapes";

import type { MonitorNode } from "../domain/shapes";

const props = defineProps<{ node: MonitorNode }>();
const emit = defineEmits<{ saved: [node: MonitorNode] }>();
const open = defineModel<boolean>("open", { default: false });

const { t } = useI18n();

const form = reactive({ label: "" });
const busy = ref(false);
const failure = ref("");

const changes = useOpenedWith(() => form.label, { open });
const savable = computed(() => changes.dirty.value && nodeNameFits(form.label));

watch(
  open,
  (standing) => {
    if (!standing) return;

    failure.value = "";
    form.label = props.node.label;
  },
  { immediate: true }
);

async function submit(): Promise<void> {
  if (!savable.value) return;

  busy.value = true;
  failure.value = "";

  try {
    const saved = await labelNode(t, props.node.name, form.label.trim());

    emit("saved", saved);
    open.value = false;
  } catch (caught) {
    failure.value = failureText(caught, t("node.error.name_failed"));
  } finally {
    busy.value = false;
  }
}
</script>
