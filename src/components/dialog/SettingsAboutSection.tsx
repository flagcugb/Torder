import { useEffect, useState } from "react";
import { getAppInfo } from "../../services/appService";
import type { AppInfo } from "../../types/settings";

export function SettingsAboutSection() {
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);

  useEffect(() => {
    let cancelled = false;
    void getAppInfo()
      .then((info) => {
        if (!cancelled) setAppInfo(info);
      })
      .catch(() => {
        if (!cancelled) setAppInfo(null);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <section className="settings-section">
      {/* 单节面板：标题与面板大标题「关于」同名，省略区块标题行 */}
      <div className="settings-row">
        <span className="settings-row-label">当前版本</span>
        <div className="settings-row-control">
          <span className="settings-version">
            {appInfo ? `v${appInfo.version}` : ""}
          </span>
        </div>
      </div>
    </section>
  );
}
