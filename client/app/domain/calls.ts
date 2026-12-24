import { relayCall } from "bmo-ui/app/domain/relay";

import { HISTORY_SPANS, LIVE_CHART_SECONDS, LIVE_KEEP_SECONDS, measures, NODE_NAME_MOST, seriesKey } from "./shapes";

import type {
  HistoryBand, HistoryMetric, HistoryRange, HistorySpan, LiveRange, MachineHardware, MonitorNode, NodeOwnershipChange,
  Translate
} from "./shapes";

// The node service's answers put in the shape the screens read, and the changes they make (`docs/api.md`, 「The
// console face」). Every call goes through the console's relay under the service's name.

const SERVICE = "node";

const NODE_CODES: Readonly<Record<string, string>> = {
  "not-found": "node.error.no_machine",
  "bad-field": "node.error.cpu_limit_range"
};

const OWNERSHIP_CODES: Readonly<Record<string, string>> = {
  "not-found": "node.error.no_node",
  "bad-field": "node.error.ownership_refused"
};

const LABEL_CODES: Readonly<Record<string, string>> = {
  "not-found": "node.error.no_node",
  "label-taken": "node.error.node_name_taken",
  "bad-field": "node.error.node_name"
};

const REMOVE_CODES: Readonly<Record<string, string>> = { conflict: "node.error.node_leave_refused" };

interface Asked {
  method?: "PATCH" | "DELETE";
  body?: Record<string, unknown>;
  query?: Record<string, string>;
  signal?: AbortSignal;
}

function ask<T>(path: string, asked: Asked = {}): Promise<T> {
  return relayCall<T>(SERVICE, path, asked as never);
}

/** A change the node service refused, thrown as the screens read it: the words for its code under `data.message`. */
async function change<T>(t: Translate, codes: Readonly<Record<string, string>>, path: string, asked: Asked): Promise<T> {
  try {
    return await ask<T>(path, asked);
  } catch (error) {
    const data = (error as { data?: Record<string, unknown> & { code?: string; error?: string } }).data;
    const key = data?.code === undefined ? undefined : codes[data.code];
    const message = key === undefined ? (data?.error ?? t("node.error.unreachable")) : t(key, { ...data, most: NODE_NAME_MOST });

    throw Object.assign(new Error(message), { data: { message } });
  }
}

interface Page<T> {
  items?: T[];
  more?: boolean;
}

interface NodeAnswer {
  name: string;
  label: string;
  kind: MonitorNode["kind"];
  thisMachine?: boolean;
  state?: MonitorNode["state"];
  tone?: MonitorNode["tone"];
  ownership?: MonitorNode["ownership"];
  account?: string | null;
  monitored?: boolean;
  agentName?: string | null;
}

interface MachineAnswer {
  name: string;
  label: string;
  kind: MachineHardware["kind"];
  tracking: boolean;
  cpuLimit?: number | null;
  readAt?: number | null;
  hardware?: MachineHardware["hardware"];
  failure?: string | null;
}

interface Band {
  min: number;
  max: number;
  mean: number;
}

interface Reading {
  at: number;
  cpu?: { usePct?: Band; celsius?: Band; watts?: Band; mhz?: Band };
  memory?: { usedGb?: Band };
  gpus?: { index: number; usePct?: Band; celsius?: Band; watts?: Band; mhz?: Band; vramUsedGb?: Band }[];
  storage?: { key: string; usedGb?: Band; celsius?: Band }[];
  fans?: { chip: string; label: string; rpm?: Band }[];
}

function path(name: string): string {
  return `/machines/${encodeURIComponent(name)}`;
}

function node(name: string): string {
  return `/nodes/${encodeURIComponent(name)}`;
}

async function nodeAnswers(): Promise<NodeAnswer[]> {
  const nodes: NodeAnswer[] = [];
  let after: string | null = null;

  for (;;) {
    const page: Page<NodeAnswer> = await ask<Page<NodeAnswer>>("/nodes", after === null ? {} : { query: { after } });
    const items = page.items ?? [];

    nodes.push(...items);

    if (page.more !== true || items.length === 0) return nodes;

    after = items.at(-1)!.name;
  }
}

/** One node as the monitor reads it. A field an older node service leaves out reads as that service meant it: no
 * state is a node never checked, no ownership a shared node, and no monitoring a node monitored where it is shared. */
function monitorNodeOf(node: NodeAnswer): MonitorNode {
  const ownership = node.ownership ?? "shared";

  return {
    name: node.name,
    label: node.label,
    kind: node.kind,
    thisMachine: node.thisMachine === true,
    connected: node.state === "connected",
    state: node.state ?? "unknown",
    tone: node.tone ?? "unknown",
    ownership,
    account: ownership === "personal" ? (node.account ?? null) : null,
    monitored: node.monitored ?? ownership === "shared"
  };
}

export async function listNodes(): Promise<MonitorNode[]> {
  return (await nodeAnswers()).map(monitorNodeOf);
}

export async function changeNodeOwnership(t: Translate, name: string, ownership: NodeOwnershipChange): Promise<MonitorNode> {
  const body = { ownership: ownership.ownership, account: ownership.ownership === "shared" ? null : ownership.account };

  return monitorNodeOf(await change<NodeAnswer>(t, OWNERSHIP_CODES, node(name), { method: "PATCH", body }));
}

export async function labelNode(t: Translate, name: string, label: string): Promise<MonitorNode> {
  return monitorNodeOf(await change<NodeAnswer>(t, LABEL_CODES, node(name), { method: "PATCH", body: { label } }));
}

/** A node taken off the list; with `leave`, a hub node's agent is first sent a leave through its hub. */
export async function removeNode(t: Translate, name: string, leave: boolean): Promise<void> {
  await change<null>(t, REMOVE_CODES, node(name), { method: "DELETE", ...(leave ? { query: { leave: "true" } } : {}) });
}

function machineOf(answer: MachineAnswer, now: number = Date.now()): MachineHardware {
  return {
    name: answer.name,
    label: answer.label,
    kind: answer.kind,
    hardware: answer.hardware ?? null,
    failure: answer.failure ?? null,
    readAt: Math.floor((answer.readAt ?? now) / 1000),
    tracking: answer.tracking,
    cpuLimit: answer.cpuLimit ?? null
  };
}

/** One machine with its latest reading, read live where the recorder holds nothing fresh of it. */
async function machineHardware(name: string, signal?: AbortSignal): Promise<MachineHardware> {
  return machineOf(await ask<MachineAnswer>(path(name), { signal }));
}

async function machineReadings(signal?: AbortSignal): Promise<MachineHardware[]> {
  const page = await ask<Page<MachineAnswer>>("/machines", { signal });

  return (page.items ?? []).map((answer) => machineOf(answer));
}

export async function changeMachine(t: Translate, name: string, changed: { tracking?: boolean; cpuLimit?: number | null }): Promise<MachineHardware> {
  return machineOf(await change<MachineAnswer>(t, NODE_CODES, path(name), { method: "PATCH", body: changed }));
}

function bandsOf(reading: Reading): [string, Band][] {
  const found: [string, Band][] = [];
  const put = (device: string, metric: HistoryMetric, band: Band | undefined): void => {
    if (band !== undefined) found.push([seriesKey(device, metric), band]);
  };

  put("cpu", "use", reading.cpu?.usePct);
  put("cpu", "temp", reading.cpu?.celsius);
  put("cpu", "watts", reading.cpu?.watts);
  put("cpu", "mhz", reading.cpu?.mhz);
  put("memory", "gb", reading.memory?.usedGb);

  for (const gpu of reading.gpus ?? []) {
    put(`gpu${gpu.index}`, "use", gpu.usePct);
    put(`gpu${gpu.index}`, "temp", gpu.celsius);
    put(`gpu${gpu.index}`, "watts", gpu.watts);
    put(`gpu${gpu.index}`, "mhz", gpu.mhz);
    put(`gpu${gpu.index}:vram`, "gb", gpu.vramUsedGb);
  }

  for (const device of reading.storage ?? []) {
    put(`storage:${device.key}`, "gb", device.usedGb);
    put(`storage:${device.key}`, "temp", device.celsius);
  }

  for (const fan of reading.fans ?? []) put(`fan:${fan.chip}:${fan.label}`, "rpm", fan.rpm);

  return found;
}

async function readings(name: string, spanMs: number, afterMs: number, limit: number): Promise<Reading[]> {
  const query = new URLSearchParams({ spanMs: String(spanMs), after: String(afterMs), limit: String(limit) });
  const page = await ask<Page<Reading>>(`${path(name)}/readings?${query}`);

  return page.items ?? [];
}

/** A machine's live readings since an instant, in seconds, no further back than the live record reaches, or over the
 * last chart minute of the console's own clock where none is named; only the figures measuring what `metrics` lists
 * where it lists any; and that clock as it answered. */
async function machineLive(name: string, since: number | null, metrics: readonly string[], now: number = Date.now()): Promise<LiveRange> {
  const nowSeconds = Math.floor(now / 1000);
  const reach = nowSeconds - LIVE_KEEP_SECONDS;
  const from = Math.max(reach, since === null ? nowSeconds - LIVE_CHART_SECONDS : Math.floor(since));
  const read = await readings(name, 1_000, from * 1000, LIVE_KEEP_SECONDS + 1);
  const at = read.map((reading) => Math.floor(reading.at / 1000));
  const series: Record<string, (number | null)[]> = {};

  read.forEach((reading, index) => {
    for (const [key, band] of bandsOf(reading)) {
      if (metrics.length > 0 && !measures(key, metrics)) continue;

      (series[key] ??= Array.from({ length: read.length }, () => null))[index] = band.mean;
    }
  });

  return { at, series, now: nowSeconds };
}

/** One span of a machine's record, ending now, gathered into the span's points. */
async function machineHistory(name: string, span: HistorySpan, now: number = Date.now()): Promise<HistoryRange> {
  const { seconds, pointSeconds } = HISTORY_SPANS[span];
  const end = Math.floor(now / 1000);
  const start = Math.floor((end - seconds) / pointSeconds) * pointSeconds;
  const at: number[] = [];

  for (let one = start; one < end; one += pointSeconds) at.push(one);

  const read = await readings(name, pointSeconds * 1000, start * 1000 - 1, at.length + 1);
  const series: Record<string, HistoryBand> = {};

  for (const reading of read) {
    const index = Math.floor((Math.floor(reading.at / 1000) - start) / pointSeconds);

    if (index < 0 || index >= at.length) continue;

    for (const [key, band] of bandsOf(reading)) {
      const kept = (series[key] ??= { min: at.map(() => null), max: at.map(() => null), mean: at.map(() => null) });

      kept.min[index] = band.min;
      kept.max[index] = band.max;
      kept.mean[index] = band.mean;
    }
  }

  return { at, pointSeconds, series };
}

/** The machine a road names, refused where it names none. */
/** The read a screen's address names: `/machines`, one machine's, or its `history?span=` or `live` record. */
export async function readMonitor<T>(url: string, options: { query?: Record<string, string>; signal?: AbortSignal } = {}): Promise<T> {
  const address = new URL(url, "http://node");
  const [, , name, record] = address.pathname.split("/");

  if (name === undefined) return (await machineReadings(options.signal)) as T;

  const machine = decodeURIComponent(name);

  if (record === "history") return (await machineHistory(machine, address.searchParams.get("span") as HistorySpan)) as T;

  if (record === "live") {
    const since = options.query?.since;

    return (await machineLive(machine, since === undefined ? null : Number(since), options.query?.metrics?.split(",") ?? [])) as T;
  }

  return (await machineHardware(machine, options.signal)) as T;
}
