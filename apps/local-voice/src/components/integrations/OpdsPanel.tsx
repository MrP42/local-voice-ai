import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type OpdsStatus, type SuiteProjekt } from "@/bindings";
import { Button } from "../ui/Button";
import { Select } from "../ui/Select";
import { errorText } from "./model";

type Outcome =
  { status: "ok"; data: OpdsStatus } | { status: "error"; error: string };

const stamp = (ms: number, language: string): string =>
  new Date(ms).toLocaleString(language, {
    dateStyle: "medium",
    timeStyle: "short",
  });

/**
 * OPDS-Katalog für E-Reader (lva#1210): standardmäßig aus, nur im lokalen Netz,
 * nur für ausgewählte Projekte. Anmeldung per Benutzername und Kennwort (HTTP
 * Basic); beide gelten nur bis zum Beenden der Freigabe, der App oder bis zum
 * Profilwechsel. Die Adresse selbst enthält kein Geheimnis.
 */
export const OpdsPanel: React.FC = () => {
  const { t, i18n } = useTranslation();
  const [status, setStatus] = useState<OpdsStatus | null>(null);
  const [addresses, setAddresses] = useState<string[]>([]);
  const [projects, setProjects] = useState<SuiteProjekt[]>([]);
  const [address, setAddress] = useState<string | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);

  const reload = useCallback(async () => {
    try {
      const [s, a, p] = await Promise.all([
        commands.opdsStatus(),
        commands.opdsAddresses(),
        commands.projekteListe(),
      ]);
      if (s.status === "ok") {
        setStatus(s.data);
        if (s.data.enabled) setSelected(s.data.collectionIds);
      }
      if (a.status === "ok") {
        setAddresses(a.data);
        setAddress((cur) =>
          cur && a.data.includes(cur) ? cur : (a.data[0] ?? null),
        );
      }
      if (p.status === "ok") setProjects(p.data.filter((x) => !x.archived));
    } catch {
      setError(t("integrations.opds.errors.generic"));
    }
  }, [t]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const fail = (raw: unknown) => {
    const code = errorText(raw);
    setError(
      t(`integrations.opds.errors.${code.replace("opds.", "") || "generic"}`, {
        defaultValue: t("integrations.opds.errors.generic"),
      }),
    );
  };

  const run = async (action: () => Promise<Outcome>) => {
    setBusy(true);
    setError(null);
    try {
      const r = await action();
      if (r.status === "error") fail(r.error);
      else {
        setStatus(r.data);
        if (r.data.enabled) setSelected(r.data.collectionIds);
      }
    } catch (e) {
      fail(e);
    }
    setBusy(false);
  };

  const enabled = status?.enabled ?? false;

  // Das Kennwort rotiert stündlich; bei aktiver Freigabe regelmäßig nachladen.
  useEffect(() => {
    if (!enabled) return;
    const id = window.setInterval(() => {
      void commands.opdsStatus().then((r) => {
        if (r.status === "ok") setStatus(r.data);
      });
    }, 30_000);
    return () => window.clearInterval(id);
  }, [enabled]);

  const toggleProject = (id: string) => {
    const next = selected.includes(id)
      ? selected.filter((x) => x !== id)
      : [...selected, id];
    setSelected(next);
    // Bei aktiver Freigabe sofort wirksam; leere Auswahl beendet die Freigabe.
    if (enabled) void run(() => commands.opdsSetCollections(next));
  };

  const copy = async (key: string, value: string | null) => {
    if (!value) return;
    try {
      await navigator.clipboard.writeText(value);
      setCopied(key);
      window.setTimeout(() => setCopied(null), 2000);
    } catch {
      setError(t("integrations.opds.errors.copy"));
    }
  };

  const fields: {
    key: string;
    label: string;
    copy: string;
    value: string | null;
  }[] = status?.enabled
    ? [
        {
          key: "url",
          label: t("integrations.opds.address"),
          copy: t("integrations.opds.copy"),
          value: status.url,
        },
        {
          key: "user",
          label: t("integrations.opds.user"),
          copy: t("integrations.opds.copyUser"),
          value: status.user,
        },
        {
          key: "password",
          label: t("integrations.opds.password"),
          copy: t("integrations.opds.copyPassword"),
          value: status.password,
        },
      ]
    : [];

  const lastRequest = status?.recentMs[0];

  return (
    <section
      className="space-y-3"
      aria-labelledby="int-sec-opds"
      data-testid="opds"
    >
      <div>
        <h2 id="int-sec-opds" className="text-sm font-semibold">
          {t("integrations.sections.opds")}
        </h2>
        <p className="text-xs text-text-muted">
          {t("integrations.sections.opdsHint")}
        </p>
      </div>

      <div
        className={`rounded-lg px-3 py-2 text-sm ${
          enabled
            ? "border border-green-600/40 bg-green-500/10"
            : "border border-mid-gray/20"
        }`}
        role="status"
        data-testid="opds-status"
        data-enabled={enabled}
      >
        <p className="font-medium">
          {enabled
            ? t("integrations.opds.status.on")
            : t("integrations.opds.status.off")}
        </p>
        {enabled && status?.url && (
          <>
            <dl className="mt-1 space-y-2">
              {fields.map((f) => (
                <div key={f.key}>
                  <dt
                    className="text-xs text-text-muted"
                    id={`opds-${f.key}-label`}
                  >
                    {f.label}
                  </dt>
                  <dd className="mt-1 flex flex-wrap items-center gap-2">
                    <code
                      className="min-w-0 flex-1 break-all rounded bg-mid-gray/10 px-2 py-1 text-xs"
                      aria-labelledby={`opds-${f.key}-label`}
                      data-testid={`opds-${f.key}`}
                    >
                      {f.value}
                    </code>
                    <Button
                      variant="secondary"
                      size="lg"
                      onClick={() => void copy(f.key, f.value)}
                      data-testid={`opds-copy-${f.key}`}
                    >
                      {copied === f.key
                        ? t("integrations.opds.copied")
                        : f.copy}
                    </Button>
                  </dd>
                </div>
              ))}
            </dl>
            {status.passwordExpiresMs != null && (
              <p
                className="mt-2 text-xs text-text-muted"
                data-testid="opds-expires"
              >
                {t("integrations.opds.passwordExpires", {
                  time: stamp(status.passwordExpiresMs, i18n.language),
                })}
              </p>
            )}
            <p className="mt-2 text-xs text-text-muted">
              {t("integrations.opds.secretHint")}
            </p>
            <p
              className="mt-1 text-xs text-text-muted"
              data-testid="opds-requests"
            >
              {lastRequest != null
                ? t("integrations.opds.requests", {
                    count: Number(status.requests),
                    time: stamp(lastRequest, i18n.language),
                  })
                : t("integrations.opds.noRequests")}
            </p>
          </>
        )}
      </div>

      <ul
        className="list-disc space-y-1 ps-5 text-xs text-text-muted"
        data-testid="opds-notices"
      >
        <li>{t("integrations.opds.lanNotice")}</li>
        {!enabled && <li>{t("integrations.opds.firewallNotice")}</li>}
        {!enabled && <li>{t("integrations.opds.policyNotice")}</li>}
        <li>{t("integrations.opds.throttled")}</li>
      </ul>

      {!enabled && (
        <div className="space-y-1">
          <label
            className="text-sm font-medium"
            id="opds-address-label"
            htmlFor="opds-address"
          >
            {t("integrations.opds.network")}
          </label>
          {addresses.length > 0 ? (
            <Select
              value={address}
              options={addresses.map((a) => ({ value: a, label: a }))}
              onChange={(v) => setAddress(v)}
              disabled={busy}
              className="max-w-xs"
              isClearable={false}
            />
          ) : (
            <p
              className="text-sm text-text-muted"
              data-testid="opds-no-network"
            >
              {t("integrations.opds.noNetwork")}
            </p>
          )}
        </div>
      )}

      <fieldset className="space-y-2">
        <legend className="text-sm font-medium">
          {t("integrations.opds.collections")}
        </legend>
        {projects.length === 0 && (
          <p className="text-sm text-text-muted" data-testid="opds-no-projects">
            {t("integrations.opds.noProjects")}
          </p>
        )}
        <ul className="grid gap-1 sm:grid-cols-2 2xl:grid-cols-3">
          {projects.map((p) => (
            <li key={p.id}>
              <label className="flex min-h-11 cursor-pointer items-center gap-3 rounded-md px-2 hover:bg-mid-gray/10">
                <input
                  type="checkbox"
                  className="h-4 w-4"
                  checked={selected.includes(p.id)}
                  disabled={busy}
                  onChange={() => toggleProject(p.id)}
                  data-testid={`opds-project-${p.id}`}
                />
                <span className="min-w-0 break-words text-sm">
                  <bdi>{p.title}</bdi>
                </span>
              </label>
            </li>
          ))}
        </ul>
      </fieldset>

      {error && (
        <p
          className="rounded-lg border border-red-600/40 bg-red-500/10 px-3 py-2 text-sm"
          role="alert"
          data-testid="opds-error"
        >
          {error}
        </p>
      )}

      <div className="flex flex-wrap gap-2">
        {enabled ? (
          <Button
            variant="secondary"
            size="lg"
            disabled={busy}
            onClick={() => void run(() => commands.opdsDisable())}
            data-testid="opds-disable"
          >
            {t("integrations.opds.disable")}
          </Button>
        ) : (
          <Button
            variant="primary"
            size="lg"
            disabled={busy || !address || selected.length === 0}
            onClick={() =>
              address && void run(() => commands.opdsEnable(address, selected))
            }
            data-testid="opds-enable"
          >
            {t("integrations.opds.enable")}
          </Button>
        )}
      </div>
    </section>
  );
};
