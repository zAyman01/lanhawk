import { useEffect, useId, useState } from "react";
import { TriangleAlert } from "lucide-react";
import { api, errorText } from "../api";
import { guessKind, ROUTER_KINDS, type RouterKind } from "../routerKinds";
import type { RouterCredentials, RouterStatus, SnmpAuth } from "../types";
import { Button } from "./Button";
import { CopyButton } from "./CopyButton";
import { field } from "./Page";
import { Segmented } from "./Segmented";
import { Select } from "./Select";

const SSH_WITH = [
  { id: "password", label: "Password" },
  { id: "key", label: "Key" },
] as const;

const SNMP_VERSIONS = [
  { id: "v3", label: "Version 3" },
  { id: "v2c", label: "Version 2c" },
] as const;

const SSH_PORT = "22";
/** The RouterOS API with and without encryption. */
const API_PORT = { tls: "8729", plain: "8728" } as const;

/** Asks which router it is, then for its login. */
export function RouterLogin({ router, onSaved }: { router: RouterStatus; onSaved: () => void }) {
  const id = useId();
  const [kind, setKind] = useState<RouterKind | null>(() => guessKind(router));
  return (
    <div className="flex flex-col gap-4 text-sm">
      <div className="flex flex-col gap-1 self-start">
        <label htmlFor={id} className="text-muted">
          Your router
        </label>
        <Select
          id={id}
          value={kind?.id ?? ""}
          placeholder="Choose…"
          options={ROUTER_KINDS.map((k) => ({ value: k.id, label: k.label }))}
          onChange={(v) => setKind(ROUTER_KINDS.find((k) => k.id === v) ?? null)}
        />
      </div>
      {kind ? (
        <LoginForm key={kind.id} kind={kind} plainPage={router.admin_page === "http"} onSaved={onSaved} />
      ) : (
        <p className="max-w-prose text-muted">
          Is yours not in the list? Then it needs no login: Lanhawk uses what the router tells every device at
          home, and what this PC sees by itself.
        </p>
      )}
    </div>
  );
}

/** The helper stores the login encrypted and never sends it back. */
function LoginForm({ kind, plainPage, onSaved }: { kind: RouterKind; plainPage: boolean; onSaved: () => void }) {
  const { form } = kind;
  const [username, setUsername] = useState(kind.user);
  const [password, setPassword] = useState("");
  const [sshWith, setSshWith] = useState<"password" | "key">("password");
  const [snmp, setSnmp] = useState<"v3" | "v2c">("v3");
  const [auth, setAuth] = useState<SnmpAuth>("sha256");
  const [privacy, setPrivacy] = useState("");
  const [tls, setTls] = useState(true);
  const [port, setPort] = useState<string>(form === "mikrotik" ? API_PORT.tls : SSH_PORT);
  const [key, setKey] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const byKey = form === "ssh" && sshWith === "key";
  const community = form === "snmp" && snmp === "v2c";
  const readable = (form === "mikrotik" && !tls) || (form === "zte" && plainPage);

  useEffect(() => {
    if (byKey && !key) api.generateRouterKey().then(setKey, (e: unknown) => setError(errorText(e)));
  }, [byKey, key]);

  const credentials = (): RouterCredentials => {
    switch (form) {
      case "ssh":
        return byKey
          ? { type: "ssh_key", data: { username, port: Number(port) } }
          : { type: "ssh_password", data: { username, password, port: Number(port) } };
      case "mikrotik":
        return { type: form, data: { username, password, port: Number(port), tls } };
      case "fritzbox":
      case "zte":
        return { type: form, data: { username, password } };
      case "snmp":
        return community
          ? { type: "snmp_community", data: { community: password } }
          : { type: "snmp_user", data: { username, auth, password, privacy: privacy || null } };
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

  return (
    <form onSubmit={(e) => void save(e)} className="flex flex-col gap-4">
      <div className="max-w-prose">
        <p>What the login adds: {kind.adds}</p>
        {kind.steps.length === 1 ? (
          <p className="mt-2 text-muted">{kind.steps[0]}</p>
        ) : (
          <ol className="mt-2 list-decimal space-y-1 pl-5 text-muted">
            {kind.steps.map((s) => (
              <li key={s}>{s}</li>
            ))}
          </ol>
        )}
      </div>
      {form === "ssh" && (
        <div className="self-start">
          <Segmented label="Sign in with" options={SSH_WITH} value={sshWith} onChange={setSshWith} />
        </div>
      )}
      {form === "snmp" && (
        <div className="self-start">
          <Segmented label="SNMP version" options={SNMP_VERSIONS} value={snmp} onChange={setSnmp} />
        </div>
      )}
      {byKey && (
        <div className="flex flex-col gap-2">
          <p className="max-w-prose text-muted">
            Add this public key on the router's page under {kind.keys}. The private part stays with Lanhawk's
            service.
          </p>
          <div className="flex items-start gap-2 rounded-lg bg-surface-2 p-3">
            <code className="max-h-24 flex-1 overflow-auto text-xs break-all select-text">
              {key ?? "Creating a key…"}
            </code>
            {key && <CopyButton text={key} what="key" />}
          </div>
        </div>
      )}
      <div className="flex flex-wrap items-start gap-3">
        {!community && (
          <Field label={form === "fritzbox" ? "User name, if the box asks for one" : "User name"}>
            <input
              className={field}
              value={username}
              maxLength={64}
              required={form !== "fritzbox"}
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => setUsername(e.target.value)}
            />
          </Field>
        )}
        {!byKey && (
          <Field label={community ? "Community name" : "Password"}>
            <input
              type="password"
              className={field}
              value={password}
              maxLength={256}
              minLength={form === "snmp" && !community ? 8 : undefined}
              // OpenWrt and RouterOS ship without a password.
              required={form !== "ssh" && form !== "mikrotik"}
              autoComplete="off"
              onChange={(e) => setPassword(e.target.value)}
            />
          </Field>
        )}
        {(form === "ssh" || form === "mikrotik") && (
          <Field label="Port">
            <input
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
        {form === "snmp" && !community && (
          <>
            <FieldFor label="Authentication">
              {(authId) => (
                <Select
                  id={authId}
                  value={auth}
                  options={[
                    { value: "sha256" as SnmpAuth, label: "SHA-256" },
                    { value: "sha1" as SnmpAuth, label: "SHA-1" },
                  ]}
                  onChange={setAuth}
                />
              )}
            </FieldFor>
            <Field label="Privacy password (AES-128), if used">
              <input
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
      {form === "mikrotik" && (
        <label className="flex items-center gap-2 self-start">
          <input
            type="checkbox"
            checked={tls}
            onChange={(e) => {
              setTls(e.target.checked);
              setPort(e.target.checked ? API_PORT.tls : API_PORT.plain);
            }}
            className="size-4 accent-accent"
          />
          Encrypted (api-ssl)
        </label>
      )}
      {readable && (
        <p className="flex max-w-prose items-start gap-2 text-warn">
          <TriangleAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
          {form === "mikrotik"
            ? "Without encryption, others on your network could read this password. Use a user that may only read."
            : "This router's page is not encrypted, so others on your network could take over the login."}
        </p>
      )}
      {error && (
        <p role="alert" className="text-bad">
          {error}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-3">
        <Button type="submit" look="primary" disabled={busy || (byKey && !key)}>
          {busy ? "Saving…" : "Save and connect"}
        </Button>
        <p className="text-muted">Stored encrypted on this PC, and used only for this router.</p>
      </div>
    </form>
  );
}

function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <label className="flex flex-col gap-1">
      <span className="text-muted">{label}</span>
      {children}
    </label>
  );
}

function FieldFor({
  label,
  children,
}: {
  label: string;
  children: (id: string) => React.ReactNode;
}) {
  const id = useId();
  return (
    <div className="flex flex-col gap-1">
      <label htmlFor={id} className="text-muted">
        {label}
      </label>
      {children(id)}
    </div>
  );
}
