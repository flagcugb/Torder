import { describe, expect, it } from "vitest";
import {
  applyTrayIntent,
  isTrayIntent,
  type TrayIntentDeps,
} from "./trayIntent";
import { SETTINGS_PANEL_IDS } from "../types/settings";

/**
 * 托盘意图的跨 IPC 边界守卫与派发决策。
 *
 * payload 形状由 Rust `tray::TrayIntent` 决定（camelCase 判别联合），
 * 到达前端时已丢失类型信息。这里验证两件事：
 *  1. 脏值不会漏进分支逻辑（尤其 `openSettings.panel` 必须是字符串）；
 *  2. 每条意图落到正确的回调，且非法面板被拦下并明确报错。
 *
 * 面板 id 的「Rust 发什么」由 src-tauri/src/tray.rs 的
 * `tray_settings_panels_match_frontend_contract` 钉住，两边成对。
 */
describe("isTrayIntent（托盘意图守卫）", () => {
  it("接受 Rust 实际产出的形状", () => {
    // 与 tray.rs::tray_intent_serializes_as_tagged_union 的输出逐字对应
    expect(
      isTrayIntent(JSON.parse('{"kind":"openSettings","panel":"sync"}')),
    ).toBe(true);
  });

  it("拒绝缺失或非法的 kind", () => {
    expect(isTrayIntent({})).toBe(false);
    expect(isTrayIntent({ kind: "unknown" })).toBe(false);
    expect(isTrayIntent({ kind: "checkUpdate" })).toBe(false);
    expect(isTrayIntent({ panel: "sync" })).toBe(false);
  });

  it("openSettings 的 panel 必须是字符串", () => {
    expect(isTrayIntent({ kind: "openSettings" })).toBe(false);
    expect(isTrayIntent({ kind: "openSettings", panel: 42 })).toBe(false);
    expect(isTrayIntent({ kind: "openSettings", panel: null })).toBe(false);
    expect(isTrayIntent({ kind: "openSettings", panel: { id: "sync" } })).toBe(
      false,
    );
  });

  it("拒绝非对象输入", () => {
    expect(isTrayIntent(null)).toBe(false);
    expect(isTrayIntent(undefined)).toBe(false);
    expect(isTrayIntent("openSettings")).toBe(false);
    expect(isTrayIntent(7)).toBe(false);
    expect(isTrayIntent([])).toBe(false);
  });

  it("空字符串 panel 通过守卫，交由白名单层拒绝", () => {
    // 守卫只保证「是字符串」，合法性判定属 isSettingsPanelId 的职责——
    // 两层分开是为了让「形状错」与「id 不认」在排查时可区分。
    expect(isTrayIntent({ kind: "openSettings", panel: "" })).toBe(true);
  });
});

function createDeps(
  overrides: Partial<TrayIntentDeps> = {},
): {
  deps: TrayIntentDeps;
  opened: string[];
  toasts: Array<{ message: string; kind: string }>;
} {
  const opened: string[] = [];
  const toasts: Array<{ message: string; kind: string }> = [];
  const deps: TrayIntentDeps = {
    openSettingsDialog: (panel) => opened.push(panel),
    onToast: (message, kind) => toasts.push({ message, kind }),
    ...overrides,
  };
  return { deps, opened, toasts };
}

describe("applyTrayIntent（派发决策）", () => {
  it("合法面板直达设置弹窗，不额外提示", () => {
    const { deps, opened, toasts } = createDeps();
    applyTrayIntent({ kind: "openSettings", panel: "sync" }, deps);
    expect(opened).toEqual(["sync"]);
    expect(toasts).toEqual([]);
  });

  it("全部白名单面板都能直达", () => {
    const { deps, opened } = createDeps();
    for (const panel of SETTINGS_PANEL_IDS) {
      applyTrayIntent({ kind: "openSettings", panel }, deps);
    }
    expect(opened).toEqual([...SETTINGS_PANEL_IDS]);
  });

  it("非法面板被拦下并给出可诊断提示", () => {
    const { deps, opened, toasts } = createDeps();
    applyTrayIntent({ kind: "openSettings", panel: "nope" }, deps);
    expect(opened).toEqual([]);
    expect(toasts).toEqual([
      { message: "无法识别的设置项：nope", kind: "error" },
    ]);
  });
});
