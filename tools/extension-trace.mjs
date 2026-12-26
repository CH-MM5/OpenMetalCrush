// The race a truck drives with MTM Drivetrain on in OpenMTM2, for crates/omc-assets/tests/extensions.rs to drive again:
//   OPENMTM2=~/dev/OpenMTM2 node tools/extension-trace.mjs
import { readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { pathToFileURL } from "node:url";

const root = pathToFileURL(`${process.env.OPENMTM2 ?? `${homedir()}/dev/OpenMTM2`}/`);
const load = (path) => import(new URL(path, root));
const { loadEngine } = await load("src/worker/script-host.js");
const { startMutators } = await load("src/worker/imported-mutators.js");
const { extensionCode, installedExtensions } = await load("src/worker/extension-store.js");
const { mutatorsFor } = await load("src/game/extensions/mutators.js");
const { indexPodFile, readPodEntryBytes } = await load("src/worker/pod-index.js");
const { createSession } = await load("src/worker/sim-worker.js");

const here = new URL("../crates/omc-assets/tests/fixtures/", import.meta.url);
loadEngine(readFileSync(new URL("src/vendor/omc-script/script.wasm", root)));
const file = new File([readFileSync(new URL("MTMDRIVE.POD", here))], "MTMDRIVE.POD");
const mounts = [{ key: "a", name: file.name, archive: await indexPodFile(file), readEntry: (entry) => readPodEntryBytes(file, entry) }];
const records = await installedExtensions(mounts), source = await extensionCode(mounts, records, "mtm-drivetrain");
const scrapePoints = [9.2, -9.2].flatMap((z) => [-3.67, 3.67].flatMap((x) => [0, 2.56, -1].map((y) => [x, y, z])));
const out = {};
for (const rules of ["mtm1", "mtm2", "omtm2", "cp4"]) {
  const [chosen] = mutatorsFor(records, {}, { version: "0.8.2", physics: rules });
  const init = { heights: new Uint8Array(65536).fill(20).buffer, weather: 0, difficulty: 1, rules, trucks: [{ truck: { scrapePoints }, start: { pos: [4000, 46, 4000], heading: 0 }, autopilot: false }] };
  const session = createSession(init, await startMutators([{ ...chosen, source }], { seed: 1 }));
  out[rules] = [];
  // Away with the wheels spinning, a turn, the handbrake, then the other way.
  for (let i = 1; i <= 240; i++) {
    const t = i / 30;
    session.advance(t, { accelerate: t < 4 || t > 5.5, left: t > 2.5 && t < 5, handbrake: t > 4 && t < 5, brake: t > 5 && t < 5.5 });
    if (i % 30 === 0) out[rules].push([...session.state.pos, ...session.state.bvel, ...session.state.tires.map((w) => w.spin), session.state.rpm]);
  }
}
writeFileSync(new URL("mtmdrive-trace.json", here), `${JSON.stringify(out)}\n`);
