import { useCallback, useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Download, FolderInput, HardDrive, RefreshCw, Search } from "lucide-react";
import { api, errorText, onDbEvent, type DbEvent, type Inventory, type ResourceKind, type UpdateCheck } from "../api";
import { FormBlock, useToast } from "../components/ui";
import { useFormat, useI18n } from "../i18n";

interface DownloadState {
  phase: string;
  done: number;
  total: number;
}

export function Databases() {
  const toast = useToast();
  const { t } = useI18n();
  const fmt = useFormat();
  const [inv, setInv] = useState<Inventory | null>(null);
  const [checks, setChecks] = useState<Record<string, UpdateCheck | "checking">>({});
  const [downloads, setDownloads] = useState<Record<string, DownloadState>>({});

  const reload = useCallback(() => {
    api
      .dbInventory()
      .then(setInv)
      .catch((e) => toast(errorText(e), true));
  }, [toast]);

  useEffect(() => {
    reload();
    const un = onDbEvent((target, ev: DbEvent | null, error, done) => {
      if (done) {
        setDownloads((d) => {
          const { [target]: _gone, ...rest } = d;
          return rest;
        });
        if (error) toast(error, true);
        reload();
        return;
      }
      if (!ev) return;
      setDownloads((d) => {
        const cur = d[target] ?? { phase: "", done: 0, total: 0 };
        if (ev.type === "phase") return { ...d, [target]: { ...cur, phase: ev.phase } };
        if (ev.type === "progress") return { ...d, [target]: { ...cur, done: ev.bytes_done, total: ev.bytes_total } };
        return d;
      });
    });
    return () => {
      un.then((f) => f());
    };
  }, [reload, toast]);

  const select = (kind: ResourceKind, path: string) =>
    api
      .dbSelect(kind, path)
      .then(reload)
      .catch((e) => toast(errorText(e), true));

  const check = async (target: string) => {
    setChecks((c) => ({ ...c, [target]: "checking" }));
    try {
      const r = await api.dbCheckUpdate(target);
      setChecks((c) => ({ ...c, [target]: r }));
    } catch (e) {
      setChecks((c) => {
        const { [target]: _gone, ...rest } = c;
        return rest;
      });
      toast(errorText(e), true);
    }
  };

  const download = (target: string) =>
    api
      .dbDownload(target)
      .then(() => setDownloads((d) => ({ ...d, [target]: { phase: "checking", done: 0, total: 0 } })))
      .catch((e) => toast(errorText(e), true));

  const importPath = async (directory: boolean) => {
    const p = await open({ directory, multiple: false });
    if (typeof p !== "string") return;
    try {
      await api.dbImport(p);
      reload();
    } catch (e) {
      toast(errorText(e), true);
    }
  };

  const changeRoot = async () => {
    const p = await open({ directory: true, multiple: false });
    if (typeof p !== "string") return;
    api
      .dbSetRoot(p)
      .then(reload)
      .catch((e) => toast(errorText(e), true));
  };

  const findDisk = async () => {
    const roots = await api.dbFindRoots();
    if (roots.length === 0) {
      toast(t("No BLAST database found in this folder."), true);
      return;
    }
    api
      .dbSetRoot(roots[0])
      .then(reload)
      .catch((e) => toast(errorText(e), true));
  };

  const progressCell = (target: string) => {
    const d = downloads[target];
    if (!d) return null;
    const pct = d.total > 0 ? (100 * d.done) / d.total : 0;
    return (
      <div style={{ minWidth: 180 }}>
        <div className="bar">
          <div style={{ width: `${pct}%` }} />
        </div>
        <span className="muted" style={{ fontSize: 12.5 }}>
          {d.phase} {d.total > 0 ? `${fmt.bytes(d.done)} / ${fmt.bytes(d.total)}` : ""}
        </span>
      </div>
    );
  };

  const updateCell = (target: string) => {
    if (downloads[target]) return progressCell(target);
    const c = checks[target];
    if (c === "checking") return <span className="muted">{t("Checking")}…</span>;
    if (c && !c.update_available) return <span className="status-word finished">{t("Up to date")}</span>;
    if (c && c.update_available)
      return (
        <button className="btn small" onClick={() => download(target)}>
          <Download size={14} />
          {t("Update")} ({c.available.slice(0, 10)})
        </button>
      );
    return (
      <button className="btn quiet small" onClick={() => check(target)}>
        <RefreshCw size={14} />
        {t("Check for updates")}
      </button>
    );
  };

  return (
    <>
      <div className="page-head bordered">
        <div className="title-row">
          <h1>{t("Databases")}</h1>
          <div className="actions">
            <button className="btn" onClick={() => importPath(true)}>
              <FolderInput size={15} />
              {t("Import from disk")}
            </button>
          </div>
        </div>
      </div>
      <div className="page-body">
        <FormBlock title={t("Database folder")}>
          <div className="field" style={{ borderBottom: 0, gridTemplateColumns: "1fr auto" }}>
            <span className="mono">{inv?.data_root ?? "…"}</span>
            <div className="control" style={{ justifyContent: "flex-end" }}>
              {inv?.free_bytes != null && <span className="muted">{t("{size} free", { size: fmt.bytes(inv.free_bytes) })}</span>}
              <button className="btn small" onClick={findDisk}>
                <HardDrive size={14} />
                {t("Find database disk")}
              </button>
              <button className="btn small" onClick={changeRoot}>
                <Search size={14} />
                {t("Change folder")}
              </button>
            </div>
          </div>
        </FormBlock>

        <FormBlock title={t("BLAST databases")}>
          {!inv ? (
            <p className="muted">{t("Loading databases…")}</p>
          ) : (
            <table className="data">
              <thead>
                <tr>
                  <th>{t("Name")}</th>
                  <th>{t("Release")}</th>
                  <th className="num">{t("Sequences")}</th>
                  <th className="num">{t("Size")}</th>
                  <th>{t("Use for new runs")}</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {inv.blast_dbs.length === 0 && (
                  <tr>
                    <td colSpan={6} className="muted">
                      {t("No BLAST database found in this folder.")}
                    </td>
                  </tr>
                )}
                {inv.blast_dbs.map((d) => (
                  <tr key={d.prefix} className={d.selected ? "selected" : undefined}>
                    <td>
                      <strong>{d.name}</strong>
                      <div className="muted" style={{ fontSize: 12.5 }}>
                        {d.error ?? d.title}
                      </div>
                    </td>
                    <td>{(d.version ?? d.date ?? "").slice(0, 10)}</td>
                    <td className="num">{d.sequences != null ? fmt.count(d.sequences) : ""}</td>
                    <td className="num">{fmt.bytes(d.size_bytes)}</td>
                    <td>
                      {d.selected ? (
                        <span className="status-word finished">{t("In use")}</span>
                      ) : (
                        <button className="btn small" onClick={() => select("blast_db", d.prefix)}>
                          {t("Use")}
                        </button>
                      )}
                    </td>
                    <td className="num">{d.origin === "managed" ? updateCell(d.name) : null}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          <div style={{ display: "flex", gap: 8, marginTop: 10 }}>
            {["nt", "core_nt", "16S_ribosomal_RNA"]
              .filter((n) => inv && !inv.blast_dbs.some((d) => d.name === n))
              .map((n) =>
                downloads[n] ? (
                  <div key={n}>{progressCell(n)}</div>
                ) : (
                  <button key={n} className="btn small" onClick={() => download(n)}>
                    <Download size={14} />
                    {t("Download")} {n}
                  </button>
                ),
              )}
          </div>
        </FormBlock>

        <FormBlock title={t("Taxonomy files")}>
          <table className="data">
            <thead>
              <tr>
                <th>{t("Name")}</th>
                <th>{t("Location")}</th>
                <th>{t("Status")}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {[
                { label: "Lineage (taxdump)", entries: inv?.taxdump ?? [], kind: "taxdump" as const, target: "taxdump" },
                { label: "Names for BLAST (taxdb)", entries: inv?.taxdb ?? [], kind: "taxdb" as const, target: "taxdb" },
              ].map((g) => {
                const e = g.entries.find((x) => x.selected) ?? g.entries[0];
                return (
                  <tr key={g.label}>
                    <td style={{ width: 230 }}>{t(g.label)}</td>
                    <td className="mono">{e?.path ?? ""}</td>
                    <td>
                      {e && e.missing.length === 0 ? (
                        <span className="status-word finished">{t("Ready")}</span>
                      ) : (
                        <span className="status-word failed">{t("Missing")}</span>
                      )}
                    </td>
                    <td className="num">
                      {e && !e.selected && e.missing.length === 0 ? (
                        <button className="btn small" onClick={() => select(g.kind, e.path)}>
                          {t("Use")}
                        </button>
                      ) : (
                        updateCell(g.target)
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </FormBlock>

        <FormBlock title={t("Host indexes")}>
          <table className="data">
            <thead>
              <tr>
                <th>{t("Name")}</th>
                <th className="num">{t("Size")}</th>
                <th>{t("Use for new runs")}</th>
              </tr>
            </thead>
            <tbody>
              {inv?.host_indexes.map((h) => (
                <tr key={h.path} className={h.selected ? "selected" : undefined}>
                  <td>
                    <strong>{h.name}</strong>
                    <div className="muted mono">{h.path}</div>
                  </td>
                  <td className="num">{fmt.bytes(h.size_bytes)}</td>
                  <td>
                    {h.selected ? (
                      <span className="status-word finished">{t("In use")}</span>
                    ) : (
                      <button className="btn small" onClick={() => select("host_index", h.path)}>
                        {t("Use")}
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <div style={{ marginTop: 10 }}>
            <button className="btn small" onClick={() => importPath(false)}>
              <FolderInput size={14} />
              {t("Add host index file")}
            </button>
          </div>
        </FormBlock>
      </div>
    </>
  );
}
