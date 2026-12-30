import React, { useState } from "react";
import { Switch } from "@fluentui/react-components";
import { useTranslation } from "react-i18next";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { formatBytes } from "@/lib/library/remove";
import { Button } from "../../../ui/Button";
import { Dialog } from "../../../ui/Dialog";
import { Input } from "../../../ui/Input";
import { Textarea } from "../../../ui/Textarea";
import { Dropdown } from "../../../ui/Dropdown";
import { TabList } from "../../../ui/TabList";
import { relativeDay } from "../projects/overviewModel";
import { fehlertext, type Aufnahme, type Quelle } from "./api";
import { AutomatikDialog } from "./AutomatikDialog";
import { ankreuzbar, istOffen, nachTagen, waehlbar } from "./plan";
import type { ImportCenter } from "./useImportCenter";
import "./importCenter.css";

const OHNE = "none";

/** „Aufnahmen importieren“ (lva#1344): Dateien und Aufnahmeordner an einer Stelle. */
export const ImportCenterDialog: React.FC<{
  center: ImportCenter;
  folders: { id: string; name: string }[];
}> = ({ center, folders }) => {
  const { t, i18n } = useTranslation();
  const [reiter, setReiter] = useState<"neu" | "alle">("neu");
  const [verwalten, setVerwalten] = useState(false);
  const k = (key: string, options?: Record<string, unknown>) =>
    t(`meetings.importCenter.${key}`, options);

  const { aufnahmen, quellen, gewaehlt, gruppen, zahlen, fortschritt } = center;
  const offene = aufnahmen.filter(istOffen);
  const tage = nachTagen(reiter === "neu" ? offene : aufnahmen, gruppen);
  const [einschalten, setEinschalten] = useState<Quelle | null>(null);
  const laedt = center.phase === "laden" || center.legtAn;
  const { einfuegen } = center;
  const alleGewaehlt =
    center.neue > 0 &&
    aufnahmen.filter(waehlbar).every((a) => gewaehlt.has(a.pfad));
  const leer = quellen.length === 0 && aufnahmen.length === 0;

  const uhrzeit = (d: Date) =>
    d.toLocaleTimeString(i18n.language, { hour: "2-digit", minute: "2-digit" });
  const dauer = (ms: number) => {
    const min = Math.floor(ms / 60_000);
    if (min < 1) return k("seconds", { s: Math.max(1, Math.round(ms / 1000)) });
    return min < 60
      ? k("minutes", { m: min })
      : k("hours", { h: Math.floor(min / 60), m: min % 60 });
  };
  const tagname = (datum: Date | null) => {
    if (!datum) return k("noDate");
    const kurz = datum.toLocaleDateString(i18n.language, {
      day: "2-digit",
      month: "2-digit",
      year: "numeric",
    });
    const nah = relativeDay(datum);
    return `${nah ? k(nah) : datum.toLocaleDateString(i18n.language, { weekday: "long" })}, ${kurz}`;
  };

  const zeile = (a: Aufnahme) => {
    const frei = ankreuzbar(a);
    const angaben = [
      a.beginn_ms !== null && uhrzeit(new Date(a.beginn_ms)),
      a.dauer_ms !== null && dauer(a.dauer_ms),
      a.groesse !== null && formatBytes(a.groesse, i18n.language),
      quellen.length > 1 && quellen.find((q) => q.id === a.quelle_id)?.name,
      a.titel && k("asMeeting", { title: a.titel }),
    ].filter(Boolean);
    return (
      <li
        key={a.pfad}
        className="impc-row"
        data-selected={frei && gewaehlt.has(a.pfad)}
        data-testid="import-center-row"
        data-state={a.zustand}
      >
        <label className={frei ? "cursor-pointer" : undefined}>
          <input
            type="checkbox"
            checked={frei && gewaehlt.has(a.pfad)}
            disabled={!frei || laedt}
            onChange={(e) => center.umschalten(a.pfad, e.target.checked)}
            aria-label={k("selectOne", { name: a.name })}
          />
          <span className="impc-text">
            <span className="impc-name">{a.name}</span>
            <span className="impc-meta">{angaben.join(" · ")}</span>
          </span>
        </label>
        <span className="impc-mark" data-state={a.zustand}>
          {k(`state.${a.zustand}`)}
        </span>
        {a.meeting_id && a.zustand !== "papierkorb" && (
          <Button
            variant="ghost"
            size="sm"
            disabled={laedt}
            onClick={() => void center.gespraechOeffnen(a.meeting_id!)}
          >
            {k("openMeeting")}
          </Button>
        )}
        {a.zustand === "nur_online" && (
          <Button
            variant="ghost"
            size="sm"
            onClick={() => void revealItemInDir(a.pfad).catch(() => undefined)}
          >
            {k("showInFolder")}
          </Button>
        )}
      </li>
    );
  };

  /** Was die Automatik eines Ordners gerade tut oder woran sie hängt. */
  const automatikZeile = (q: Quelle) => {
    const stand = center.autoStand[q.id];
    if (!q.automatisch) return null;
    if (stand?.fehler)
      return (
        <p role="alert" className="impc-error">
          {k("auto.stopped", { reason: fehlertext(stand.fehler, t) })}
        </p>
      );
    const angaben = [
      k("auto.on"),
      stand && stand.geladen > 0 && k("auto.loaded", { count: stand.geladen }),
      stand &&
        stand.nur_online > 0 &&
        k("auto.online", { count: stand.nur_online }),
      stand &&
        stand.nicht_lesbar > 0 &&
        k("auto.unreadable", { count: stand.nicht_lesbar }),
    ].filter(Boolean);
    return <p className="impc-meta">{angaben.join(" · ")}</p>;
  };

  const knopftext =
    zahlen.aufnahmen === 0
      ? k("load")
      : zahlen.aufnahmen === zahlen.gespraeche
        ? k("loadRecordings", {
            recordings: k("recordings", { count: zahlen.aufnahmen }),
          })
        : k("loadAs", {
            recordings: k("recordings", { count: zahlen.aufnahmen }),
            meetings: k("meetings", { count: zahlen.gespraeche }),
          });

  return (
    <Dialog
      className="max-w-[800px] impc"
      contentFades={false}
      open={center.offen}
      dismissible={!laedt}
      closeOnBackdrop={false}
      onOpenChange={(o) => {
        if (!o) center.schliessen();
      }}
      title={k("title")}
      closeLabel={t("common.close")}
      footer={
        <div className="impc-foot">
          {(!leer || einfuegen) && (
            <>
              <label className="impc-consent">
                <input
                  type="checkbox"
                  checked={center.zustimmung}
                  disabled={laedt}
                  onChange={(e) => center.setZustimmung(e.target.checked)}
                  data-testid="import-center-consent"
                />
                <span>{k(einfuegen ? "paste.consent" : "consent")}</span>
              </label>
              <div className="impc-project">
                <span aria-hidden="true">{k("project")}</span>
                <Dropdown
                  ariaLabel={k("project")}
                  options={[
                    { value: OHNE, label: k("noProject") },
                    ...folders.map((f) => ({ value: f.id, label: f.name })),
                  ]}
                  selectedValue={
                    folders.some((f) => f.id === center.projekt)
                      ? center.projekt
                      : OHNE
                  }
                  onSelect={(v) => center.setProjekt(v === OHNE ? null : v)}
                  disabled={laedt}
                />
              </div>
            </>
          )}
          <div className="impc-actions">
            {einfuegen && (
              <Button
                variant="primary"
                onClick={() => void center.textAnlegen()}
                disabled={!center.zustimmung || laedt}
                data-testid="import-center-paste-create"
              >
                {k("paste.create")}
              </Button>
            )}
            {!leer && !einfuegen && (
              <Button
                variant="primary"
                onClick={() => void center.laden()}
                disabled={!center.zustimmung || zahlen.aufnahmen === 0 || laedt}
                data-testid="import-center-load"
              >
                {knopftext}
              </Button>
            )}
            <Button
              variant="secondary"
              disabled={center.legtAn}
              onClick={
                einfuegen
                  ? () => center.setEinfuegen(null)
                  : laedt
                    ? center.abbrechen
                    : center.schliessen
              }
            >
              {einfuegen
                ? k("paste.back")
                : leer
                  ? t("common.close")
                  : t("meetings.consent.cancel")}
            </Button>
          </div>
        </div>
      }
    >
      <div data-testid="import-center" className="impc-body">
        {center.fehler && (
          <p
            role="alert"
            className="impc-alert"
            data-testid="import-center-error"
          >
            {center.fehler}
          </p>
        )}
        {center.texte > 0 && (
          <p
            role="status"
            className="impc-meta"
            data-testid="import-center-texts"
          >
            {k("textsLater", { count: center.texte })}
          </p>
        )}

        {einfuegen ? (
          <div className="impc-paste">
            <label>
              <span>{k("paste.title")}</span>
              <Input
                value={einfuegen.titel}
                placeholder={k("paste.defaultTitle")}
                disabled={laedt}
                maxLength={300}
                autoFocus
                onChange={(e) =>
                  center.setEinfuegen({ ...einfuegen, titel: e.target.value })
                }
                data-testid="import-center-paste-title"
              />
            </label>
            <label>
              <span>{k("paste.text")}</span>
              <Textarea
                value={einfuegen.text}
                rows={12}
                disabled={laedt}
                onChange={(e) =>
                  center.setEinfuegen({ ...einfuegen, text: e.target.value })
                }
                data-testid="import-center-paste-text"
              />
            </label>
            <p className="impc-meta">{k("paste.hint")}</p>
          </div>
        ) : (
          <>
            <div className="impc-quick">
              <Button
                variant="secondary"
                disabled={laedt}
                onClick={() => void center.dateienWaehlen()}
                data-testid="import-center-files"
              >
                {k("pickFiles")}
              </Button>
              <Button
                variant="secondary"
                disabled={laedt}
                onClick={() => void center.ausZwischenablage()}
                data-testid="import-center-paste"
              >
                {k("paste.button")}
              </Button>
              <span className="impc-meta">{k("pickHint")}</span>
            </div>

            {quellen.length === 0 ? (
              <div className="impc-empty">
                <h3>{k("empty.title")}</h3>
                <p>{k("empty.body")}</p>
                <Button
                  variant={leer ? "primary" : "secondary"}
                  disabled={laedt}
                  onClick={() => void center.ordnerHinzufuegen()}
                  data-testid="import-center-add-folder"
                >
                  {k("folders.pick")}
                </Button>
              </div>
            ) : (
              <section aria-label={k("folders.title")}>
                <div className="impc-sources">
                  <div className="impc-sourcelist">
                    {quellen.map((q) => (
                      <div key={q.id} className="impc-source">
                        <div className="min-w-0 flex-1">
                          <h3>{q.name}</h3>
                          <p className="impc-meta" title={q.pfad}>
                            {q.pfad}
                          </p>
                          {center.quellenFehler[q.id] && (
                            <p role="alert" className="impc-error">
                              {center.quellenFehler[q.id]}
                            </p>
                          )}
                          {automatikZeile(q)}
                        </div>
                        <Switch
                          checked={q.automatisch}
                          disabled={laedt}
                          label={k("auto.switch")}
                          labelPosition="before"
                          aria-label={k("auto.switchNamed", { name: q.name })}
                          onChange={(_e, data) =>
                            data.checked
                              ? setEinschalten(q)
                              : void center.automatik(q.id, false)
                          }
                          data-testid="import-center-auto"
                        />
                        {verwalten && (
                          <Button
                            variant="ghost"
                            size="sm"
                            disabled={laedt}
                            aria-label={k("folders.removeNamed", {
                              name: q.name,
                            })}
                            onClick={() => void center.ordnerEntfernen(q.id)}
                          >
                            {k("folders.remove")}
                          </Button>
                        )}
                      </div>
                    ))}
                  </div>
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-expanded={verwalten}
                    onClick={() => setVerwalten((v) => !v)}
                    data-testid="import-center-manage"
                  >
                    {verwalten ? k("folders.done") : k("folders.manage")}
                  </Button>
                </div>
                {verwalten && (
                  <div className="impc-quick">
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={laedt}
                      onClick={() => void center.ordnerHinzufuegen()}
                      data-testid="import-center-add-folder"
                    >
                      {k("folders.add")}
                    </Button>
                    <span className="impc-meta">{k("folders.removeHint")}</span>
                  </div>
                )}
              </section>
            )}

            {!leer && (
              <>
                <div className="impc-status" role="status">
                  <span className="impc-meta">
                    {center.phase
                      ? `${k(laedt ? "loading" : "checking")}${
                          fortschritt && fortschritt.gesamt > 0
                            ? ` ${k("progress", { done: fortschritt.fertig, total: fortschritt.gesamt })}`
                            : ""
                        }`
                      : center.geprueft
                        ? k("checkedAt", { time: uhrzeit(center.geprueft) })
                        : ""}
                  </span>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() =>
                      center.phase ? center.abbrechen() : void center.pruefen()
                    }
                  >
                    {center.phase ? k("stop") : k("checkAgain")}
                  </Button>
                </div>
                <div className="impc-bar">
                  <TabList
                    compact
                    ariaLabel={k("filter")}
                    tabs={[
                      { id: "neu", label: k("tabNew"), zaehler: offene.length },
                      {
                        id: "alle",
                        label: k("tabAll"),
                        zaehler: aufnahmen.length,
                      },
                    ]}
                    value={reiter}
                    onChange={setReiter}
                  />
                  <span className="flex-1" />
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={center.neue === 0 || laedt}
                    onClick={() => center.alleWaehlen(!alleGewaehlt)}
                    data-testid="import-center-all"
                  >
                    {alleGewaehlt ? k("selectNone") : k("selectAll")}
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={
                      zahlen.aufnahmen < 2 || zahlen.gespraeche === 1 || laedt
                    }
                    onClick={center.zusammenlegen}
                    data-testid="import-center-merge"
                  >
                    {k("merge")}
                  </Button>
                </div>
                {tage.length === 0 ? (
                  <p className="impc-none">
                    {center.phase === "pruefen"
                      ? k("checking")
                      : reiter === "neu" && aufnahmen.length > 0
                        ? k("nothingNew")
                        : k("nothingFound")}
                  </p>
                ) : (
                  <div className="impc-list">
                    {tage.map((tag) => (
                      <section key={tag.datum?.getTime() ?? "ohne"}>
                        <h4>{tagname(tag.datum)}</h4>
                        <ul>
                          {tag.eintraege.map((e) =>
                            e.art === "einzeln" ? (
                              zeile(e.aufnahme)
                            ) : (
                              <li
                                key={e.aufnahmen[0].pfad}
                                className="impc-group"
                                data-testid="import-center-group"
                              >
                                <div className="impc-grouphead">
                                  <div className="min-w-0 flex-1">
                                    <span className="impc-name">
                                      {k("group.title")}
                                    </span>
                                    <span className="impc-meta">
                                      {k(
                                        center.vorschlag(e.aufnahmen[0].pfad)
                                          ? "group.suggested"
                                          : "group.manual",
                                      )}
                                    </span>
                                  </div>
                                  <Button
                                    variant="ghost"
                                    size="sm"
                                    disabled={laedt}
                                    onClick={() =>
                                      center.trennen(e.aufnahmen[0].pfad)
                                    }
                                  >
                                    {k("group.split")}
                                  </Button>
                                </div>
                                <ul>{e.aufnahmen.map(zeile)}</ul>
                              </li>
                            ),
                          )}
                        </ul>
                      </section>
                    ))}
                  </div>
                )}
              </>
            )}
          </>
        )}
      </div>
      <AutomatikDialog
        quelle={einschalten}
        neue={
          aufnahmen.filter(
            (a) =>
              a.quelle_id === einschalten?.id &&
              istOffen(a) &&
              a.zustand !== "vermutlich_vorhanden",
          ).length
        }
        onClose={() => setEinschalten(null)}
        onConfirm={async (bestandLaden) => {
          const id = einschalten?.id;
          setEinschalten(null);
          if (id) await center.automatik(id, true, bestandLaden, true);
        }}
      />
    </Dialog>
  );
};
