import { useEffect, useState } from "react";
import { Save } from "lucide-react";
import { api, errorText, type AppConfig, type ToolStatus } from "../api";
import { Field, FormBlock, NumberInput, PathInput, useToast } from "../components/ui";
import { useI18n, type Lang } from "../i18n";
import { useTheme, type ThemeChoice } from "../theme";

export function Settings() {
  const toast = useToast();
  const { t, lang, setLang } = useI18n();
  const { choice, setChoice } = useTheme();
  const [cfg, setCfg] = useState<AppConfig | null>(null);
  const [tools, setTools] = useState<ToolStatus[]>([]);
  const [version, setVersion] = useState("");

  useEffect(() => {
    api.getSettings().then(setCfg).catch((e) => toast(errorText(e), true));
    api.toolsStatus().then(setTools).catch(() => {});
    api.appInfo().then((i) => setVersion(i.version)).catch(() => {});
  }, [toast]);

  if (!cfg) return null;
  const set = <K extends keyof AppConfig>(k: K, v: AppConfig[K]) => setCfg({ ...cfg, [k]: v });

  const saveSettings = () =>
    api
      .saveSettings(cfg)
      .then(() => toast(t("Settings saved")))
      .catch((e) => toast(errorText(e), true));

  return (
    <>
      <div className="page-head bordered">
        <div className="title-row">
          <h1>{t("Settings")}</h1>
          <div className="actions">
            <button className="btn primary" onClick={saveSettings}>
              <Save size={15} />
              {t("Save settings")}
            </button>
          </div>
        </div>
      </div>
      <div className="page-body">
        <FormBlock title={t("Appearance")}>
          <Field label={t("Theme")}>
            <select value={choice} onChange={(e) => setChoice(e.target.value as ThemeChoice)}>
              <option value="light">{t("Light")}</option>
              <option value="dark">{t("Dark")}</option>
              <option value="system">{t("System")}</option>
            </select>
          </Field>
          <Field label={t("Language")}>
            <select value={lang} onChange={(e) => setLang(e.target.value as Lang)}>
              <option value="en">English</option>
              <option value="tr">Türkçe</option>
            </select>
          </Field>
        </FormBlock>

        <FormBlock title={t("Storage")}>
          <Field label={t("Runs folder")} hint={t("Runs and results are stored here, on this computer.")}>
            <PathInput value={cfg.data_root} directory label={t("Runs folder")} onChange={(v) => set("data_root", v ?? "")} />
          </Field>
          <Field label={t("Database folder")}>
            <PathInput value={cfg.db_root} directory label={t("Database folder")} onChange={(v) => set("db_root", v)} />
          </Field>
        </FormBlock>

        <FormBlock title={t("Performance")}>
          <Field label={t("CPU threads")} hint={t("Default for new runs. 0 uses all cores.")}>
            <NumberInput value={cfg.threads} min={0} step={1} onChange={(v) => set("threads", v ?? 0)} />
          </Field>
        </FormBlock>

        <FormBlock title={t("Bundled tools")}>
          <table className="data">
            <thead>
              <tr>
                <th>{t("Tool")}</th>
                <th>{t("Version")}</th>
                <th>{t("Location")}</th>
              </tr>
            </thead>
            <tbody>
              {tools.map((tool) => (
                <tr key={tool.name}>
                  <td>{tool.name}</td>
                  <td>{tool.version ?? <span className="status-word failed">{t("Missing")}</span>}</td>
                  <td className="mono muted wrap">{tool.path ?? tool.error}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="muted" style={{ marginTop: 10 }}>
            BlastApp {version}
          </p>
        </FormBlock>
      </div>
    </>
  );
}
