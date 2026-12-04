import { useEffect, useState } from "react";
import {
  open as openFileDialog,
  save as saveFileDialog,
} from "@tauri-apps/plugin-dialog";
import {
  Copy,
  FileDown,
  FileUp,
  FolderOpen,
  FolderInput,
  HardDrive,
  RotateCcw,
} from "lucide-react";
import type { ToastKind } from "../../types/ui";
import { usePresence } from "../../hooks/usePresence";
import { ToggleSwitch } from "../common/ToggleSwitch";
import { ConfirmDialog } from "./ConfirmDialog";
import {
  backupDatabase,
  exportBackupPackage,
  getStorageLocation,
  importMigrationPackage,
  migrateStorageDirectory,
  previewMigrationPackage,
  restoreDefaultStorageDirectory,
  revealStorageDirectory,
  type BackupImportPreview,
  type ImportMode,
  type StorageLocation,
} from "../../services/backupService";
import { upsertSetting } from "../../services/settingsService";
import { isTauri } from "@tauri-apps/api/core";
import { isMobile } from "../../utils/platform";
import { normalizeError } from "../../utils/normalizeError";

export function SettingsBackupSection({
  autoBackup,
  onAutoBackupChange,
  onClose,
  onToast,
}: {
  autoBackup: boolean;
  onAutoBackupChange: (enabled: boolean) => void;
  onClose: () => void;
  onToast: (message: string, type: ToastKind) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [storageLocation, setStorageLocation] =
    useState<StorageLocation | null>(null);
  const [pendingDestination, setPendingDestination] = useState<string | null>(
    null,
  );
  const [restoreRequested, setRestoreRequested] = useState(false);
  const [migrationPreview, setMigrationPreview] =
    useState<BackupImportPreview | null>(null);
  // 确认浮层走 usePresence（rendered + phase），避免裸条件渲染缺失退场动画
  const migrationPresence = usePresence(migrationPreview, 280);
  const migrateConfirm = usePresence(pendingDestination, 220);
  const restoreConfirm = usePresence(restoreRequested, 220);
  // 迁移包需要系统保存/打开对话框，浏览器 mock 没有该能力
  const migrationsAvailable = isTauri() && !isMobile();

  useEffect(() => {
    let cancelled = false;
    void getStorageLocation()
      .then((location) => {
        if (!cancelled) setStorageLocation(location);
      })
      .catch(() => {
        if (!cancelled) setStorageLocation(null);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function handleBackup() {
    setBusy(true);
    try {
      await backupDatabase();
      onToast("备份完成", "success");
    } catch (error) {
      onToast(`备份失败: ${String(error)}`, "error");
    } finally {
      setBusy(false);
    }
  }

  async function handleAutoBackupToggle(enabled: boolean) {
    try {
      await upsertSetting("autoBackup", enabled);
      onAutoBackupChange(enabled);
      onToast(enabled ? "已开启自动备份" : "已关闭自动备份", "info");
    } catch (error) {
      onToast(`设置保存失败: ${String(error)}`, "error");
    }
  }

  /** 导出完整迁移包到用户选定位置（含事项、清单、设置、附件）。 */
  async function handleExportPackage() {
    try {
      const destination = await saveFileDialog({
        title: "导出完整备份",
        defaultPath: `Torder_${new Date().toISOString().slice(0, 10)}.torder`,
        filters: [{ name: "Torder 备份", extensions: ["torder"] }],
      });
      if (!destination) return; // 用户取消
      setBusy(true);
      await exportBackupPackage(destination);
      onToast("完整备份已导出", "success");
    } catch (error) {
      onToast(`导出失败: ${String(error)}`, "error");
    } finally {
      setBusy(false);
    }
  }

  /** 选一个迁移包并预览内容，预览确认后才执行恢复。 */
  async function handlePickPackage() {
    try {
      const selected = await openFileDialog({
        title: "选择备份文件",
        multiple: false,
        directory: false,
        filters: [
          { name: "Torder 备份", extensions: ["torder", "zip", "sqlite"] },
        ],
      });
      if (!selected || Array.isArray(selected)) return; // 用户取消
      setBusy(true);
      const preview = await previewMigrationPackage(selected);
      setMigrationPreview(preview);
    } catch (error) {
      onToast(`无法读取备份: ${String(error)}`, "error");
    } finally {
      setBusy(false);
    }
  }

  async function handleMigration(mode: ImportMode) {
    const preview = migrationPreview;
    if (!preview) return;
    setBusy(true);
    try {
      await importMigrationPackage(preview.path, mode);
      onClose();
      // 与恢复同理：整库/大范围变更后必须重载，让所有查询重新命中新数据。
      window.location.reload();
    } catch (error) {
      setMigrationPreview(null);
      onToast(`导入失败: ${String(error)}`, "error");
    } finally {
      setBusy(false);
    }
  }

  async function handlePickStorageDirectory() {
    if (!migrationsAvailable) {
      onToast("浏览器预览不会真正搬家", "info");
      return;
    }
    try {
      const selected = await openFileDialog({
        title: "选择存储目录",
        directory: true,
        multiple: false,
      });
      if (!selected || Array.isArray(selected)) return;
      setPendingDestination(selected);
    } catch (error) {
      onToast(`无法选择目录: ${normalizeError(error)}`, "error");
    }
  }

  async function handleMigrateConfirm() {
    const destination = pendingDestination;
    if (!destination) return;
    setBusy(true);
    try {
      await migrateStorageDirectory(destination);
      onToast("存储位置已更改，应用即将重启", "success");
      setPendingDestination(null);
    } finally {
      setBusy(false);
    }
  }

  async function handleRestoreConfirm() {
    setBusy(true);
    try {
      await restoreDefaultStorageDirectory();
      onToast("已恢复默认位置，应用即将重启", "success");
      setRestoreRequested(false);
    } finally {
      setBusy(false);
    }
  }

  async function handleRevealDirectory() {
    if (!migrationsAvailable) {
      onToast("浏览器预览无法打开系统目录", "info");
      return;
    }
    try {
      await revealStorageDirectory();
    } catch (error) {
      onToast(`无法打开目录: ${normalizeError(error)}`, "error");
    }
  }

  async function handleCopyPath() {
    const path = storageLocation?.currentPath;
    if (!path) return;
    try {
      await navigator.clipboard.writeText(path);
      onToast("路径已复制", "success");
    } catch {
      onToast("无法复制路径", "error");
    }
  }

  return (
    <>
      {!isMobile() && (
        <section className="settings-section">
          <h3 className="settings-section-title">存储位置</h3>
          <div className="settings-row">
            <div className="settings-row-copy">
              <span className="settings-row-label">当前目录</span>
              <span className="settings-row-desc settings-storage-path">
                {storageLocation?.currentPath ?? "读取中…"}
              </span>
            </div>
          </div>
          <button
            type="button"
            className="settings-row settings-row-action"
            disabled={busy || !storageLocation}
            onClick={() => void handleRevealDirectory()}
          >
            <span className="settings-row-label settings-row-nav-label">
              <FolderOpen aria-hidden="true" className="icon-sm" />
              打开目录
            </span>
          </button>
          <button
            type="button"
            className="settings-row settings-row-action"
            disabled={busy || !storageLocation}
            onClick={() => void handleCopyPath()}
          >
            <span className="settings-row-label settings-row-nav-label">
              <Copy aria-hidden="true" className="icon-sm" />
              复制路径
            </span>
          </button>
          <button
            type="button"
            className="settings-row settings-row-action"
            disabled={busy}
            onClick={() => void handlePickStorageDirectory()}
          >
            <span className="settings-row-label settings-row-nav-label">
              <FolderInput aria-hidden="true" className="icon-sm" />
              更改位置…
            </span>
          </button>
          {storageLocation?.isCustom && (
            <button
              type="button"
              className="settings-row settings-row-action"
              disabled={busy}
              onClick={() => setRestoreRequested(true)}
            >
              <span className="settings-row-label settings-row-nav-label">
                <RotateCcw aria-hidden="true" className="icon-sm" />
                恢复默认位置
              </span>
            </button>
          )}
          <p className="settings-section-hint">
            更改后应用会重启。原目录不会自动删除，确认无误后再手动清理。
          </p>
        </section>
      )}

      <section className="settings-section">
        <h3 className="settings-section-title">备份与迁移</h3>
        {/* 三条命令各自占一整行：动作就是行本身，不再一排方框挤在一条线上 */}
        <button
          type="button"
          className="settings-row settings-row-action"
          disabled={busy}
          onClick={() => void handleBackup()}
        >
          <span className="settings-row-label settings-row-nav-label">
            <HardDrive aria-hidden="true" className="icon-sm" />
            立即备份
          </span>
        </button>
        {migrationsAvailable && (
          <>
            <button
              type="button"
              className="settings-row settings-row-action"
              disabled={busy}
              onClick={() => void handleExportPackage()}
            >
              <span className="settings-row-label settings-row-nav-label">
                <FileDown aria-hidden="true" className="icon-sm" />
                导出完整备份
              </span>
            </button>
            <button
              type="button"
              className="settings-row settings-row-action"
              disabled={busy}
              onClick={() => void handlePickPackage()}
            >
              <span className="settings-row-label settings-row-nav-label">
                <FileUp aria-hidden="true" className="icon-sm" />
                从备份恢复
              </span>
            </button>
          </>
        )}
        <div className="settings-row">
          <div className="settings-row-copy">
            <span className="settings-row-label">启动时自动备份</span>
            <span className="settings-row-desc">每次启动后自动存一份快照</span>
          </div>
          <div className="settings-row-control">
            <ToggleSwitch
              checked={autoBackup}
              label="启动时自动备份"
              disabled={busy}
              onChange={(next) => void handleAutoBackupToggle(next)}
            />
          </div>
        </div>
      </section>

      <ConfirmDialog
        state={
          migrateConfirm.rendered && migrateConfirm.value
            ? {
                title: "更改存储位置？",
                body: `数据将复制到「${migrateConfirm.value}」，然后重启应用。原目录会保留，确认无误后再手动删除。`,
                confirmText: "更改并重启",
                onConfirm: handleMigrateConfirm,
              }
            : null
        }
        presence={migrateConfirm.phase}
        onClose={() => setPendingDestination(null)}
      />

      <ConfirmDialog
        state={
          restoreConfirm.rendered
            ? {
                title: "恢复默认存储位置？",
                body: "数据将复制回默认目录，然后重启应用。当前自定义目录会保留。",
                confirmText: "恢复并重启",
                onConfirm: handleRestoreConfirm,
              }
            : null
        }
        presence={restoreConfirm.phase}
        onClose={() => setRestoreRequested(false)}
      />

      {migrationPresence.rendered && migrationPresence.value && (
        <div
          className={`dialog-overlay restore-confirm-overlay ${migrationPresence.className}`}
        >
          <div
            className="restore-confirm-card"
            role="alertdialog"
            aria-modal="true"
          >
            <h3>从备份恢复</h3>
            <p>
              <strong>{migrationPresence.value.name}</strong> 包含：
            </p>
            <ul className="settings-migration-summary">
              <li>{migrationPresence.value.taskCount} 个事项</li>
              <li>{migrationPresence.value.listCount} 个清单</li>
              <li>{migrationPresence.value.recurringRuleCount} 条循环规则</li>
              <li>{migrationPresence.value.calendarEventCount} 个日程</li>
              <li>{migrationPresence.value.settingCount} 项设置</li>
            </ul>
            <div className="settings-migration-modes">
              <button
                type="button"
                className="btn-secondary"
                disabled={busy}
                onClick={() => setMigrationPreview(null)}
              >
                取消
              </button>
              <button
                type="button"
                className="btn-secondary"
                disabled={busy}
                onClick={() => void handleMigration("merge")}
              >
                合并导入
              </button>
              <button
                type="button"
                className="btn-danger-solid"
                disabled={busy}
                onClick={() => void handleMigration("replace")}
              >
                替换全部数据
              </button>
            </div>
            <p className="settings-migration-hint">
              合并会保留现有数据，只补齐备份里的内容（同名清单自动复用）；
              替换会清空当前数据、完全回到备份状态（恢复前会自动存一份当前数据副本）。
            </p>
          </div>
        </div>
      )}
    </>
  );
}
