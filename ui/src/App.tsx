import { useCallback, useEffect, useState } from "react";
import { Database, Monitor, Moon, Plus, Settings as SettingsIcon, Sun } from "lucide-react";
import { api, onRunEvent, onRunFinished, type RunSummary } from "./api";
import iconUrl from "./assets/icon.png";
import { StatusWord } from "./components/ui";
import { useFormat, useI18n, type Lang } from "./i18n";
import { Databases } from "./pages/Databases";
import { NewRun } from "./pages/NewRun";
import { RunView } from "./pages/RunView";
import { Settings } from "./pages/Settings";
import { useTheme, type ThemeChoice } from "./theme";

type Page = { kind: "new" } | { kind: "run"; id: string } | { kind: "databases" } | { kind: "settings" };

export function App() {
  const { t, lang, setLang } = useI18n();
  const { choice, setChoice } = useTheme();
  const fmt = useFormat();
  const [page, setPage] = useState<Page | null>(null);
  const [runs, setRuns] = useState<RunSummary[] | null>(null);
  const [progress, setProgress] = useState<Record<string, number>>({});

  const reload = useCallback(() => {
    api
      .listRuns()
      .then(setRuns)
      .catch(() => setRuns([]));
  }, []);

  useEffect(() => {
    reload();
    const un1 = onRunFinished(() => reload());
    const un2 = onRunEvent((id, ev) => {
      if (ev.type === "progress" && ev.total > 0) setProgress((p) => ({ ...p, [id]: ev.done / ev.total }));
      if (ev.type === "stage" || ev.type === "sample_done") reload();
    });
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
    };
  }, [reload]);

  // Open the latest run on start; new users land on the new-run flow.
  useEffect(() => {
    if (page || runs === null) return;
    setPage(runs.length ? { kind: "run", id: runs[0].id } : { kind: "new" });
  }, [runs, page]);

  const themes: { id: ThemeChoice; icon: typeof Sun; label: string }[] = [
    { id: "light", icon: Sun, label: t("Light") },
    { id: "dark", icon: Moon, label: t("Dark") },
    { id: "system", icon: Monitor, label: t("System") },
  ];
  const langs: Lang[] = ["en", "tr"];

  return (
    <div className="app">
      <nav className="side" aria-label="Main">
        <div className="wordmark">
          <img src={iconUrl} alt="" />
          BlastApp
        </div>
        <button className="btn primary new-run" onClick={() => setPage({ kind: "new" })}>
          <Plus size={16} />
          {t("New run")}
        </button>

        <div className="side-heading">{t("Runs")}</div>
        <div className="run-list">
          {runs?.length === 0 && <p className="side-empty">{t("No runs yet")}</p>}
          {runs?.map((r) => {
            const active = page?.kind === "run" && page.id === r.id;
            const p = progress[r.id];
            return (
              <button
                key={r.id}
                className={`run-item${active ? " active" : ""}`}
                aria-current={active ? "page" : undefined}
                onClick={() => setPage({ kind: "run", id: r.id })}
              >
                <span className="name">{r.name}</span>
                <span className="line">
                  <span>
                    {fmt.day(r.created)}, {t(r.samples === 1 ? "{n} sample" : "{n} samples", { n: r.samples })}
                  </span>
                  {r.status !== "finished" && (
                    <StatusWord
                      status={r.status}
                      suffix={r.status === "running" && p !== undefined ? `${Math.floor(p * 100)} %` : undefined}
                    />
                  )}
                </span>
                {r.status === "running" && (
                  <div className="progress">
                    <div style={{ width: `${(p ?? 0) * 100}%` }} />
                  </div>
                )}
              </button>
            );
          })}
        </div>

        <div className="side-foot">
          <button
            className={`nav-link${page?.kind === "databases" ? " active" : ""}`}
            onClick={() => setPage({ kind: "databases" })}
          >
            <Database size={16} />
            {t("Databases")}
          </button>
          <button
            className={`nav-link${page?.kind === "settings" ? " active" : ""}`}
            onClick={() => setPage({ kind: "settings" })}
          >
            <SettingsIcon size={16} />
            {t("Settings")}
          </button>
          <div className="prefs">
            <div className="seg" role="group" aria-label={t("Theme")}>
              {themes.map((th) => (
                <button
                  key={th.id}
                  aria-pressed={choice === th.id}
                  title={th.label}
                  aria-label={th.label}
                  onClick={() => setChoice(th.id)}
                >
                  <th.icon size={14} />
                </button>
              ))}
            </div>
            <div className="seg" role="group" aria-label={t("Language")} style={{ marginLeft: "auto" }}>
              {langs.map((l) => (
                <button key={l} aria-pressed={lang === l} onClick={() => setLang(l)}>
                  {l.toUpperCase()}
                </button>
              ))}
            </div>
          </div>
        </div>
      </nav>

      <main className="main">
        {page?.kind === "new" && (
          <NewRun
            onStarted={(id) => {
              reload();
              setPage({ kind: "run", id });
            }}
            onOpenDatabases={() => setPage({ kind: "databases" })}
          />
        )}
        {page?.kind === "run" && (
          <RunView
            key={page.id}
            runId={page.id}
            onChanged={reload}
            onDeleted={() => {
              reload();
              setPage({ kind: "new" });
            }}
          />
        )}
        {page?.kind === "databases" && <Databases />}
        {page?.kind === "settings" && <Settings />}
      </main>
    </div>
  );
}
