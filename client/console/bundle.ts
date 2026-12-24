import MonitorDevices from "../app/components/MonitorDevices.vue";
import MonitorMachine from "../app/components/MonitorMachine.vue";
import MonitorNodes from "../app/components/MonitorNodes.vue";

import "./screens.css";

import type { ConsoleBundleModule } from "bmo-ui/shared/console-manifest";

// The console bundle's module (bmo-ui's `docs/console-bundles.md`): the machines and the node list, panels of the
// console's monitor screen, and one machine's screen under it.
const bundle: ConsoleBundleModule = {
  routes: [],
  panels: { devices: MonitorDevices, nodes: MonitorNodes, machine: MonitorMachine }
};

export default bundle;
