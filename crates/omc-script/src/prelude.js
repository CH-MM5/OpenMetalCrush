// The host's side of the box (lib.rs). Numbers cross in one block of 64-bit floats, B; the author's functions see plain
// objects, made once and filled for each call. The block's places are lib.rs `slot`.
(function (B, seed) {
  // Nothing that tells the time: two machines must get the same results.
  for (const name of ["Date", "performance"]) delete globalThis[name];
  let state = seed >>> 0;
  Math.random = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const parse = JSON.parse;
  const wheel = {}, truck = {}, game = { settings: {}, dt: 0 };
  let ext = null, before = null, after = null;
  // The format's draft functions, which no version runs yet: code that counts on one is refused, not run without it.
  const later = ["start", "tick", "beforeTruckStep", "drive", "held", "touch", "finish", "view", "netState", "applyNet"];
  const hook = (name) => {
    const f = ext[name];
    if (f === undefined || f === null) return null;
    if (typeof f !== "function") throw new TypeError(`${name} is not a function`);
    return f;
  };
  return {
    // Which of the two hooks it has: 1 beforeDrive, 2 afterDrive.
    use(exported) {
      if (typeof exported !== "object" || exported === null) throw new TypeError("MAIN.JS has no default export");
      ext = exported;
      for (const name of later) if (typeof ext[name] === "function") throw new TypeError(`this version of the game cannot run ${name}`);
      before = hook("beforeDrive");
      after = hook("afterDrive");
      return (before ? 1 : 0) + (after ? 2 : 0);
    },
    settings(json) { game.settings = parse(json); },
    call(stage) {
      wheel.index = B[0]; wheel.front = B[0] < 2; wheel.onGround = B[1] !== 0; game.dt = B[2];
      truck.speed = B[3]; truck.forwardSpeed = B[4]; wheel.roadSpeed = B[5]; truck.gearRatio = B[6]; truck.throttle = B[7];
      truck.rpm = B[8]; wheel.previousSpin = B[9]; truck.tireRadius = B[10]; truck.transferRatio = B[11];
      truck.manualGears = B[12] !== 0; truck.handbrake = B[13] !== 0;
      wheel.brake = B[14]; wheel.torqueRpm = B[15]; wheel.torqueScale = B[16];
      if (stage === 0) {
        wheel.drive = wheel.drag = wheel.limit = wheel.force = wheel.spin = 0; wheel.gripScale = 1;
        if (before === null) return;
        before.call(ext, wheel, truck, game);
        B[14] = wheel.brake; B[15] = wheel.torqueRpm; B[16] = wheel.torqueScale;
      } else if (after !== null) {
        wheel.drive = B[17]; wheel.drag = B[18]; wheel.limit = B[19]; wheel.force = B[20]; wheel.spin = B[21]; wheel.gripScale = B[22];
        after.call(ext, wheel, truck, game);
        B[20] = wheel.force; B[21] = wheel.spin; B[22] = wheel.gripScale;
      }
    },
  };
})
