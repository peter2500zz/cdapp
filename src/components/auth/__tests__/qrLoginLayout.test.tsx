import { expect, test } from "bun:test";
import { fileURLToPath } from "node:url";

test("桌面 KOOK 三种登录方式、扫码状态占位和 ScreenViewers 焦点外框", async () => {
  const script = `
    import solidPlugin from "vite-plugin-solid";
    import { Window } from "happy-dom";
    const sp = solidPlugin();
    sp.configResolved?.({ root: process.cwd(), command: "serve", isProduction: false, define: {} });
    Bun.plugin({
      name: "solid-tsx",
      setup(build) {
        build.onLoad({ filter: /\\.tsx$/ }, async (args) => {
          const src = await Bun.file(args.path).text();
          const fn = typeof sp.transform === "function" ? sp.transform : sp.transform.handler;
          const res = await fn.call({}, src, args.path, { ssr: false });
          return { contents: res.code, loader: "ts" };
        });
      },
    });
    const w = new Window();
    Object.assign(globalThis, {
      window: w,
      document: w.document,
      navigator: w.navigator,
      Node: w.Node,
      Element: w.Element,
      HTMLElement: w.HTMLElement,
      HTMLDivElement: w.HTMLDivElement,
      HTMLButtonElement: w.HTMLButtonElement,
      HTMLHeadElement: w.HTMLHeadElement,
      SVGElement: w.SVGElement,
      Event: w.Event,
      MouseEvent: w.MouseEvent,
      PointerEvent: w.PointerEvent ?? w.MouseEvent,
      KeyboardEvent: w.KeyboardEvent,
      FocusEvent: w.FocusEvent,
      MutationObserver: w.MutationObserver,
      getComputedStyle: w.getComputedStyle.bind(w),
      requestAnimationFrame: (cb) => setTimeout(cb, 0),
      cancelAnimationFrame: (id) => clearTimeout(id),
      innerWidth: 1280,
      innerHeight: 800,
    });
    const { runQrLoginDomSuite } = await import("./src/components/auth/__tests__/helpers/qrLoginDomSuite.tsx");
    await runQrLoginDomSuite();
    const { runKookLoginDomSuite } = await import("./src/components/auth/__tests__/helpers/kookLoginDomSuite.tsx");
    await runKookLoginDomSuite();
    console.log("QR_LAYOUT_SUITE_OK");
    await w.happyDOM.close();
  `;
  const child = Bun.spawn({
    cmd: [process.execPath, "--conditions=browser", "-e", script],
    cwd: fileURLToPath(new URL("../../../../", import.meta.url)),
    stdout: "pipe",
    stderr: "pipe",
  });
  const [stdout, stderr, code] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  if (code !== 0) {
    throw new Error(`QrLogin DOM suite failed (code ${code}):\n${stderr}\n${stdout}`);
  }
  expect(stdout).toContain("QR_LAYOUT_SUITE_OK");
}, 20000);
