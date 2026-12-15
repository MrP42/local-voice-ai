//! Duenne Befehlshuelle ueber `managers::planning` (Besprechungsplanung, lva#534, P3; Muster
//! `commands/calendar.rs`). Die Logik und die Transaktionen stehen in `managers/planning`; Fehler
//! sind die String-Codes des Crates `besprechungsplanung` (`plan_nicht_gefunden`,
//! `status_uebergang_ungueltig`, `einwilligung_nachweis_fehlt`, ...) plus die der App
//! (`verknuepfung_fehlt`, `marke_fehlt`, `termin_belegt`, `status_geaendert`, ...).

use std::sync::Arc;

use besprechungsplanung::consent::StartModus;
use besprechungsplanung::invitation::{self, Einladung, Gestaltung};
use besprechungsplanung::model::{Consent, Plan, PlanInput, PlanLink, PlanStatus};
use besprechungsplanung::protokoll::Erreicht;
use besprechungsplanung::rules::{self, Hinweis, LokaleZeit, Regeln};
use besprechungsplanung::sync::Ereignis;
use tauri::{Manager, State};

use crate::managers::meetings::store::{Meeting, MeetingStore};
use crate::managers::planning::adapter_c::{self, AbgleichBericht};
use crate::managers::planning::protokoll::{
    self, ProtokollEntwurf, ProtokollStand, VorlageErgebnis,
};
use crate::managers::planning::{self, EinwilligungsEintrag};

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Notizen-Start einer Planung (P4): legt einen leeren Eintrag an (Notizblock ohne Aufnahme) und
/// verknuepft ihn mit der Planung. Fehler: `plan_nicht_gefunden`, `title_empty`, `title_too_long`.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_notizen_starten(
    app: tauri::AppHandle,
    id: String,
    title: String,
) -> Result<Meeting, String> {
    let store = app
        .try_state::<Arc<MeetingStore>>()
        .ok_or_else(|| "meetings_unavailable".to_string())?;
    let store = Arc::clone(&store);
    let meeting = tauri::async_runtime::spawn_blocking(move || {
        planning::notizen_anlegen(&store, &id, &title, now_ms())
    })
    .await
    .map_err(|e| format!("Planung abgebrochen: {e}"))??;
    crate::managers::meetings::search::indexer::submit(
        &app,
        crate::managers::meetings::search::indexer::IndexJob::Meeting(meeting.id.clone()),
    );
    Ok(meeting)
}

/// Die Datenbankarbeit gehoert nicht auf den Async-Worker: `BEGIN IMMEDIATE` kann auf eine
/// Schreibsperre warten (laufender Kalenderabruf, Aufnahme), deshalb `spawn_blocking`.
async fn blockierend<T, F>(store: State<'_, Arc<MeetingStore>>, arbeit: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&MeetingStore) -> Result<T, String> + Send + 'static,
{
    let store = Arc::clone(&store);
    tauri::async_runtime::spawn_blocking(move || arbeit(&store))
        .await
        .map_err(|e| format!("Planung abgebrochen: {e}"))?
}

#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_anlegen(
    store: State<'_, Arc<MeetingStore>>,
    input: PlanInput,
) -> Result<Plan, String> {
    blockierend(store, move |store| {
        planning::plan_anlegen(store, &input, now_ms())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_aendern(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
    input: PlanInput,
) -> Result<Plan, String> {
    blockierend(store, move |store| {
        planning::plan_aendern(store, &id, &input, now_ms())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_laden(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<Option<Plan>, String> {
    blockierend(store, move |store| planning::plan_laden(store, &id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_liste(
    store: State<'_, Arc<MeetingStore>>,
) -> Result<Vec<Plan>, String> {
    blockierend(store, planning::plan_liste).await
}

/// Weiches Loeschen (Papierkorb).
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_loeschen(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<(), String> {
    blockierend(store, move |store| {
        planning::plan_loeschen(store, &id, now_ms())
    })
    .await
}

/// Status von Hand setzen. `verknuepft`, `verschoben` und `abgesagt` setzt nur der Abgleich mit
/// dem Kalender (`status_nur_durch_abgleich`).
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_status_setzen(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
    status: PlanStatus,
) -> Result<(), String> {
    blockierend(store, move |store| {
        planning::status_setzen(store, &id, status, now_ms())
    })
    .await
}

/// Einladungstext (HTML und Text, Marke `lva-plan:<id>`) der gespeicherten Planung und Vermerk der
/// Uebergabe an Outlook: die Planung wird `uebergeben`, der Abgleich sucht danach die Marke im
/// Kalender. Ohne `gestaltung` gilt die neutrale.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_einladung(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
    gestaltung: Option<Gestaltung>,
) -> Result<Einladung, String> {
    blockierend(store, move |store| {
        planning::einladung_erzeugen(store, &id, &gestaltung.unwrap_or_default(), now_ms())
    })
    .await
}

/// Regelpruefung (P2, lva#534) einer Eingabe, ohne zu speichern: die Hinweise der Oberflaeche
/// (Titel, Dauer, Agenda gegen Dauer, Zeitrahmen). `beginn` ist die lokale Uhrzeit des Termins,
/// sofern bekannt; ohne sie entfallen die Zeitregeln. Nur `Stufe::Fehler` verhindert das
/// Speichern bzw. die Uebergabe; es gelten dieselben Regeln wie beim Anlegen.
#[tauri::command]
#[specta::specta]
pub fn besprechungsplanung_pruefen(input: PlanInput, beginn: Option<LokaleZeit>) -> Vec<Hinweis> {
    rules::pruefen(&input, beginn, &Regeln::default())
}

/// Vorschau des Einladungstexts (HTML und Text) einer Eingabe. Anders als
/// `besprechungsplanung_einladung` speichert sie nichts und uebergibt nichts an Outlook: kein
/// Statuswechsel, keine Verknuepfung. `id` ist die Id einer gespeicherten Planung (fuer die Marke);
/// ohne sie steht eine Platzhalter-Kennung darin. Ohne `gestaltung` gilt die neutrale.
#[tauri::command]
#[specta::specta]
pub fn besprechungsplanung_vorschau(
    input: PlanInput,
    id: Option<String>,
    gestaltung: Option<Gestaltung>,
) -> Einladung {
    invitation::vorschau(id.as_deref(), &input, &gestaltung.unwrap_or_default())
}

/// Die Verknuepfung der Planung mit ihrem Termin (`None`, solange nichts uebergeben wurde).
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_verknuepfung(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<Option<PlanLink>, String> {
    blockierend(store, move |store| planning::verknuepfung_laden(store, &id)).await
}

/// Einwilligung einer Person setzen (Zustimmung und Ablehnung nur mit Zeitpunkt und Kanal).
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_einwilligung_setzen(
    app: tauri::AppHandle,
    store: State<'_, Arc<MeetingStore>>,
    einwilligung: Consent,
) -> Result<(), String> {
    blockierend(store, move |store| {
        planning::einwilligung_setzen(store, &einwilligung, now_ms())?;
        crate::managers::meetings::retention::sweep(
            store,
            chrono::Utc::now().timestamp(),
            Some(&app),
        )
        .map(|_| ())
        .map_err(|_| "audio_delete_failed".to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_einwilligungen(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<Vec<Consent>, String> {
    blockierend(store, move |store| planning::einwilligungen(store, &id)).await
}

/// Ergaenzt Anwesende der geplanten Besprechung fuer das Einwilligungs-Tor (P4).
/// Fehler: `besprechung_ohne_planung`, `person_ungueltig`.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_anwesende_ergaenzen(
    store: State<'_, Arc<MeetingStore>>,
    meeting_id: String,
    id: String,
    personen: Vec<String>,
) -> Result<(), String> {
    blockierend(store, move |store| {
        planning::anwesende_ergaenzen(store, &meeting_id, &id, &personen)
    })
    .await
}

/// Verlauf der Einwilligungen (aelteste zuerst), als Nachweis.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_einwilligungs_verlauf(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<Vec<EinwilligungsEintrag>, String> {
    blockierend(store, move |store| {
        planning::einwilligungs_verlauf(store, &id)
    })
    .await
}

/// Wie die Besprechung startet: mit Transkription nur, wenn sie geplant ist und alle Anwesenden
/// nachweislich zugestimmt haben; sonst nur Notizen (mit den offenen und abgelehnten Personen).
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_start_modus(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
    anwesende: Vec<String>,
) -> Result<StartModus, String> {
    blockierend(store, move |store| {
        planning::start_modus(store, &id, &anwesende)
    })
    .await
}

/// Die Verschiebung zur Kenntnis genommen: der Merker faellt, `verschoben` wird `verknuepft`.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_verschiebung_bestaetigen(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<PlanLink, String> {
    blockierend(store, move |store| {
        planning::verschiebung_bestaetigen(store, &id, now_ms())
    })
    .await
}

/// Loest die Bindung an den bisherigen Termin (nur auf ausdrueckliche Auswahl der Nutzerin bzw. des
/// Nutzers): der naechste Abgleich verknuepft ueber die Marke neu.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_identitaet_loesen(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<PlanLink, String> {
    blockierend(store, move |store| {
        planning::identitaet_loesen(store, &id, now_ms())
    })
    .await
}

/// Bestaetigte Auswahl eines Termins aus dem Kalender-Cache (`event_key`): fuer mehrdeutige
/// Marken (Serien) und den Wechsel des Termins. Der Termin muss die Marke der Planung tragen.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_termin_waehlen(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
    event_key: String,
) -> Result<Vec<Ereignis>, String> {
    blockierend(store, move |store| {
        adapter_c::termin_waehlen(store, &id, &event_key, now_ms())
    })
    .await
}

/// Gleicht alle offenen Planungen jetzt mit dem Kalender-Cache ab (sonst nach jedem Abruf).
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_abgleichen(
    store: State<'_, Arc<MeetingStore>>,
) -> Result<AbgleichBericht, String> {
    let store = Arc::clone(&store);
    tauri::async_runtime::spawn_blocking(move || adapter_c::abgleich_lauf(&store, now_ms()))
        .await
        .map_err(|e| format!("Abgleich abgebrochen: {e}"))?
}

// ---------------------------------------------------------------------------
// P5 (lva#736): Protokoll aus der Agenda, "Ziel erreicht", Freigabe, Entwurf an die Teilnehmenden
// ---------------------------------------------------------------------------

/// Stand des Protokolls einer Planung (Besprechung, Fassung, "Ziel erreicht", Freigabe).
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_protokoll_stand(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<ProtokollStand, String> {
    blockierend(store, move |store| protokoll::stand(store, &id)).await
}

/// Legt die Protokollvorlage aus der Agenda an und ordnet sie der Besprechung zu. Das Protokoll
/// selbst erzeugt danach `meetings_generate_minutes` mit dieser Vorlage (Einwilligungs-Tor inklusive).
/// Fehler: `plan_nicht_gefunden`, `besprechung_fehlt`, `template_invalid:...`.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_protokollvorlage(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<VorlageErgebnis, String> {
    blockierend(store, move |store| {
        protokoll::vorlage_anlegen(store, &id, now_ms())
    })
    .await
}

/// "Ziel erreicht" von Hand setzen (`None` nimmt die Bewertung zurueck); das Protokollkopf-Feld
/// wird nachgeschrieben. Ein Modell setzt es nie.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_erreicht_setzen(
    app: tauri::AppHandle,
    store: State<'_, Arc<MeetingStore>>,
    id: String,
    erreicht: Option<Erreicht>,
) -> Result<ProtokollStand, String> {
    let stand = blockierend(store, move |store| {
        protokoll::erreicht_setzen(store, &id, erreicht, now_ms())
    })
    .await?;
    if let Some(meeting_id) = stand.meeting_id.clone() {
        crate::managers::meetings::search::indexer::submit(
            &app,
            crate::managers::meetings::search::indexer::IndexJob::Meeting(meeting_id),
        );
    }
    Ok(stand)
}

/// Gibt das juengste Protokoll frei (Mensch). Danach darf der Entwurf entstehen; jede Aenderung
/// des Textes hebt die Freigabe auf.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_protokoll_freigeben(
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<ProtokollStand, String> {
    blockierend(store, move |store| {
        protokoll::freigeben(store, &id, now_ms())
    })
    .await
}

/// Entwurf an die Teilnehmenden aus dem freigegebenen Protokoll (ohne Transkript, ohne Modell).
/// Ausgegeben wird er ueber `meeting_followup_open` (Kopieren, `mailto:`, `.eml`); versendet wird
/// nie automatisch. Die eigenen Adressen (`meeting_self_emails`) stehen nicht im An-Feld.
#[tauri::command]
#[specta::specta]
pub async fn besprechungsplanung_protokoll_entwurf(
    app: tauri::AppHandle,
    store: State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<ProtokollEntwurf, String> {
    let eigene = crate::settings::get_settings(&app).meeting_self_emails;
    blockierend(store, move |store| protokoll::entwurf(store, &id, &eigene)).await
}
