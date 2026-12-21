import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen } from "lucide-react";
import type { RunStatus } from "../api";
import { useI18n } from "../i18n";

export function FormBlock(props: { title: ReactNode; lead?: ReactNode; children: ReactNode }) {
  return (
    <section className="form-block">
      <h2>{props.title}</h2>
      {props.lead && <p className="lead">{props.lead}</p>}
      <div>{props.children}</div>
    </section>
  );
}

export function Field(props: { label: string; hint?: ReactNode; children: ReactNode; htmlFor?: string }) {
  return (
    <div className="field">
      <label htmlFor={props.htmlFor}>{props.label}</label>
      <div className="control">{props.children}</div>
      {props.hint && <div className="hint">{props.hint}</div>}
    </div>
  );
}

/** Number input that keeps the typed text while editing and reports parsed values. */
export function NumberInput(props: {
  value: number | null;
  onChange: (v: number | null) => void;
  step?: number;
  min?: number;
  max?: number;
  allowEmpty?: boolean;
  disabled?: boolean;
  id?: string;
  width?: number;
  label?: string;
}) {
  const [text, setText] = useState(props.value === null ? "" : String(props.value));
  useEffect(() => {
    const parsed = text.trim() === "" ? null : Number(text);
    if (parsed !== props.value) setText(props.value === null ? "" : String(props.value));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.value]);
  return (
    <input
      id={props.id}
      type="number"
      aria-label={props.label}
      value={text}
      step={props.step ?? "any"}
      min={props.min}
      max={props.max}
      disabled={props.disabled}
      style={props.width ? { width: props.width } : undefined}
      onChange={(e) => {
        setText(e.target.value);
        if (e.target.value.trim() === "") {
          if (props.allowEmpty) props.onChange(null);
          return;
        }
        const v = Number(e.target.value);
        if (!Number.isNaN(v)) props.onChange(v);
      }}
    />
  );
}

export function PathInput(props: {
  value: string | null;
  onChange: (v: string | null) => void;
  directory?: boolean;
  placeholder?: string;
  filters?: { name: string; extensions: string[] }[];
  disabled?: boolean;
  label?: string;
}) {
  const { t } = useI18n();
  const browse = async () => {
    const picked = await open({
      directory: props.directory ?? false,
      multiple: false,
      filters: props.filters,
      defaultPath: props.value ?? undefined,
    });
    if (typeof picked === "string") props.onChange(picked);
  };
  return (
    <div className="path-input">
      <input
        type="text"
        aria-label={props.label}
        value={props.value ?? ""}
        placeholder={props.placeholder}
        disabled={props.disabled}
        onChange={(e) => props.onChange(e.target.value === "" ? null : e.target.value)}
      />
      <button className="btn" onClick={browse} disabled={props.disabled}>
        <FolderOpen size={15} />
        {t("Choose…")}
      </button>
    </div>
  );
}

const STATUS_LABEL: Record<RunStatus, string> = {
  created: "Not started",
  running: "Running",
  finished: "Finished",
  cancelled: "Stopped",
  failed: "Failed",
};

export function StatusWord(props: { status: RunStatus; suffix?: string }) {
  const { t } = useI18n();
  return (
    <span className={`status-word ${props.status}`}>
      {t(STATUS_LABEL[props.status])}
      {props.suffix ? ` ${props.suffix}` : ""}
    </span>
  );
}

export function Dialog(props: { title: string; children: ReactNode; footer: ReactNode; onClose: () => void }) {
  const { onClose } = props;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return (
    <div className="dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="dialog" role="dialog" aria-modal="true" aria-label={props.title}>
        <h2>{props.title}</h2>
        <div className="body">{props.children}</div>
        <div className="footer">{props.footer}</div>
      </div>
    </div>
  );
}

interface ToastState {
  text: string;
  error: boolean;
}

const ToastContext = createContext<(text: string, error?: boolean) => void>(() => {});

export function ToastProvider(props: { children: ReactNode }) {
  const [toast, setToast] = useState<ToastState | null>(null);
  const show = useCallback((text: string, error = false) => setToast({ text, error }), []);
  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => setToast(null), toast.error ? 9000 : 4500);
    return () => clearTimeout(timer);
  }, [toast]);
  return (
    <ToastContext.Provider value={show}>
      {props.children}
      {toast && (
        <div className={`toast${toast.error ? " error" : ""}`} role="status" onClick={() => setToast(null)}>
          {toast.text}
        </div>
      )}
    </ToastContext.Provider>
  );
}

export const useToast = () => useContext(ToastContext);

/** Renders a taxon name, italic when it is a genus or species binomial. */
export function Taxon(props: { name: string; rank?: string }) {
  const italic = props.rank === "genus" || props.rank === "species";
  return italic ? <em className="taxon">{props.name}</em> : <>{props.name}</>;
}
