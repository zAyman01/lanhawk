import { useId, useState } from "react";
import { Copy } from "lucide-react";
import { api, errorText } from "../api";
import type { AdapterKind, RouterCredentials, SnmpAuth } from "../types";
import { Segmented } from "./Segmented";

type Method = "ssh_password" | "ssh_key" | "snmp_community" | "snmp_user";

const METHODS = [
  { id: "ssh_password", label: "OpenWrt password" },
  { id: "ssh_key", label: "OpenWrt key" },
  { id: "snmp_community", label: "SNMP" },
  { id: "snmp_user", label: "SNMPv3" },
] as const;

const field =
  "rounded-lg border border-line bg-surface-2 px-3 py-2 text-sm select-text disabled:opacity-60";

/** Login for the router. The helper stores it encrypted and never returns it. */
export function RouterLogin({ suggested, onSaved }: { suggested: AdapterKind; onSaved: () => void }) {
  const id = useId();
  const [method, setMethod] = useState<Method>(suggested === "snmp" ? "snmp_community" : "ssh_password");
  const [username, setUsername] = useState("root");
  const [port, setPort] = useState("22");
  const [password, setPassword] = useState("");
  const [privacy, setPrivacy] = useState("");
  const [auth, setAuth] = useState<SnmpAuth>("sha256");
  const [key, setKey] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const ssh = method === "ssh_password" || method === "ssh_key";

  const pick = (m: Method) => {
    setMethod(m);
    setError(null);
    setPassword("");
    setPrivacy("");
    setUsername(m === "snmp_user" ? "" : "root");
    if (m === "ssh_key" && !key) {
      api.generateRouterKey().then(setKey, (e: unknown) => setError(errorText(e)));
    }
  };

  const credentials = (): RouterCredentials => {
    switch (method) {
      case "ssh_password":
        return { type: method, data: { username, password, port: Number(port) } };
      case "ssh_key":
        return { type: method, data: { username, port: Number(port) } };
      case "snmp_community":
        return { type: method, data: { community: password } };
      case "snmp_user":
        return { type: method, data: { username, auth, password, privacy: privacy || null } };
    }
  };

  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      await api.setRouterCredentials(credentials());
      setPassword("");
      setPrivacy("");
      setError(null);
      onSaved();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const copy = async () => {
    if (!key) return;
    try {
      await navigator.clipboard.writeText(key);
      setCopied(true);
    } catch {
      setError("Could not copy. Select the key and press Ctrl+C.");
    }
  };

  return (
    <form onSubmit={(e) => void save(e)} className="flex flex-col gap-4">
      <div className="self-start">
        <Segmented label="Login type" options={METHODS} value={method} onChange={pick} />
      </div>
      {method === "ssh_key" && (
        <div className="flex flex-col gap-2 text-sm">
          <p className="text-muted">
            Add this public key on the router under System, Administration, SSH-Keys. The private part
            stays with Lanhawk's service.
          </p>
          <div className="flex items-start gap-2">
            <code className="max-h-24 flex-1 overflow-auto rounded-lg bg-surface-2 p-3 text-xs break-all select-text">
              {key ?? "Creating a key…"}
            </code>
            <button
              type="button"
              disabled={!key}
              onClick={() => void copy()}
              className="flex items-center gap-2 rounded-lg border border-line px-3 py-2 hover:bg-surface-2 disabled:opacity-60"
            >
              <Copy className="size-4" aria-hidden />
              <span aria-live="polite">{copied ? "Copied" : "Copy"}</span>
            </button>
          </div>
        </div>
      )}
      <div className="flex flex-wrap gap-3">
        {method !== "snmp_community" && (
          <Field id={`${id}-user`} label="User name">
            <input
              id={`${id}-user`}
              className={field}
              value={username}
              maxLength={64}
              required
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => setUsername(e.target.value)}
            />
          </Field>
        )}
        {method !== "ssh_key" && (
          <Field id={`${id}-pass`} label={method === "snmp_community" ? "Community" : "Password"}>
            <input
              id={`${id}-pass`}
              type="password"
              className={field}
              value={password}
              maxLength={256}
              minLength={method === "snmp_user" ? 8 : undefined}
              required={!ssh}
              autoComplete="off"
              onChange={(e) => setPassword(e.target.value)}
            />
          </Field>
        )}
        {ssh && (
          <Field id={`${id}-port`} label="SSH port">
            <input
              id={`${id}-port`}
              type="number"
              min={1}
              max={65535}
              required
              className={`${field} w-24`}
              value={port}
              onChange={(e) => setPort(e.target.value)}
            />
          </Field>
        )}
        {method === "snmp_user" && (
          <>
            <Field id={`${id}-auth`} label="Authentication">
              <select
                id={`${id}-auth`}
                className={field}
                value={auth}
                onChange={(e) => setAuth(e.target.value as SnmpAuth)}
              >
                <option value="sha256">SHA-256</option>
                <option value="sha1">SHA-1</option>
              </select>
            </Field>
            <Field id={`${id}-priv`} label="Privacy password (AES-128), if used">
              <input
                id={`${id}-priv`}
                type="password"
                className={field}
                value={privacy}
                minLength={8}
                maxLength={256}
                autoComplete="off"
                onChange={(e) => setPrivacy(e.target.value)}
              />
            </Field>
          </>
        )}
      </div>
      {error && (
        <p role="alert" className="text-sm text-bad">
          {error}
        </p>
      )}
      <button
        type="submit"
        disabled={busy || (method === "ssh_key" && !key)}
        className="self-start rounded-lg bg-accent/10 px-4 py-2 text-sm font-medium text-accent hover:bg-accent/15 disabled:opacity-60"
      >
        {busy ? "Saving…" : "Save and connect"}
      </button>
    </form>
  );
}

function Field({ id, label, children }: { id: string; label: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-1 text-sm">
      <label htmlFor={id} className="text-muted">
        {label}
      </label>
      {children}
    </div>
  );
}
