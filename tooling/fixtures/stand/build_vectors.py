"""Synthetische, explizit erwartete Vertragsvektoren; kein zweiter Reducer."""

import json
import math
import struct
from pathlib import Path

ROOT = Path(__file__).parent
EV = {"transcript_version": 1, "segment_id": "s1", "start": 0, "end": 1000}
SEG = {
    "transcript_version": 1,
    "id": "s1",
    "start": 0,
    "end": 1000,
    "text": "Anna übernimmt den Bericht bis Freitag. Wir entscheiden uns für Blau.",
    "speaker": "Anna",
}


def state(**changes):
    out = dict(
        schema="lva.stand/2",
        summary="",
        summary_evidence=[],
        blocks=[],
        agenda=[],
        recommendations=[],
        transcript_version=1,
        processed_through=0,
        rejected=0,
        stale_epochs=0,
        legacy_v1=None,
    )
    out.update(changes)
    return out


def block(id="b1", **changes):
    out = dict(
        id=id,
        title="Bericht",
        start=0,
        end=None,
        status="open",
        evidence=[EV],
        items=[],
    )
    out.update(changes)
    return out


def item(id="q1", kind="question", text="Welche Farbe?", **changes):
    out = dict(
        id=id,
        kind=kind,
        text=text,
        status="open",
        owner=None,
        due=None,
        evidence=[EV],
        answer_evidence=[],
    )
    out.update(changes)
    return out


def rec(id="r1", **changes):
    out = dict(
        id=id,
        kind="next_step",
        text="Bericht gemeinsam prüfen",
        status="proposed",
        is_proposal=True,
        evidence=[EV],
    )
    out.update(changes)
    return out


def step(id, op, n, **changes):
    out = dict(
        step_id=id,
        writer="pc",
        writer_epoch=1,
        sequence=n,
        author="modell",
        predecessors=[],
        evidence=[EV],
        op=op,
    )
    out.update(changes)
    return out


def takeover(id, writer, epoch, acknowledged, **changes):
    return step(
        id,
        "schreibrecht_uebernehmen",
        1,
        writer=writer,
        writer_epoch=epoch,
        author="person",
        evidence=[],
        neuer_schreiber=writer,
        epoche=epoch,
        bestaetigt_bis=acknowledged,
        **changes,
    )


OPEN = step("01", "open_block", 1, block=block())
ADD = step("02", "add", 2, block_id="b1", item=item(), predecessors=["01"])
BASE = state(blocks=[block(items=[item()])], processed_through=1000)


def emit(name, description, steps, expected, rejected=(), initial=None, merge=False):
    data = dict(
        name=name,
        beschreibung=description,
        ausgang=initial,
        segmente=[SEG],
        schritte=steps,
        erwartet=dict(
            stand=json.dumps(
                expected, ensure_ascii=False, sort_keys=True, separators=(",", ":")
            ),
            verworfen=[
                dict(schritt_id=id, grund=reason) for id, reason in sorted(rejected)
            ],
        ),
    )
    if merge:
        data["merge"] = True
    (ROOT / (name + ".json")).write_text(
        json.dumps(data, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )


emit("01-leer", "Leere Schrittmenge", [], state())
items = [
    item(),
    item("d1", "decision", "Blau"),
    item("t1", "task", "Bericht", owner="Anna", due="Freitag"),
    item("k1", "statement", "Der Bericht entsteht."),
]
steps = [OPEN, ADD] + [
    step(f"0{n}", "add", n, block_id="b1", item=i, predecessors=["01"])
    for n, i in enumerate(items[1:], 3)
]
steps += [
    step("06", "close_block", 6, target_id="b1", predecessors=["01"]),
    step("07", "set_summary", 7, summary="Der Bericht entsteht. Blau ist beschlossen."),
]
emit(
    "02-verlauf",
    "Block, vier Eintragsarten, Abschluss und Kurzfassung",
    steps,
    state(
        blocks=[block(items=items, end=1000, status="closed")],
        summary="Der Bericht entsteht. Blau ist beschlossen.",
        summary_evidence=[EV],
        processed_through=1000,
    ),
)
emit(
    "03-ohne-beleg",
    "Neuer Inhalt ohne Beleg verändert den Stand nicht",
    [step("x", "open_block", 1, block=block(), evidence=[])],
    state(rejected=1),
    [("x", "missing_evidence")],
)
emit(
    "04-modell-vorschlag",
    "Modell allein schlägt nur eine Antwort vor",
    [
        OPEN,
        ADD,
        step("03", "answer", 3, target_id="q1", evidence=[], predecessors=["02"]),
    ],
    state(
        blocks=[block(items=[item(status="answer_proposed")])], processed_through=1000
    ),
)
emit(
    "05-person-bestaetigt",
    "Person bestätigt anhand vorhandener Belege",
    [
        OPEN,
        ADD,
        step(
            "03",
            "answer",
            3,
            target_id="q1",
            evidence=[],
            author="person",
            predecessors=["02"],
        ),
    ],
    state(blocks=[block(items=[item(status="answered")])], processed_through=1000),
)
emit(
    "06-modell-mit-beleg",
    "Antwort mit geprüftem Beleg darf abschließen",
    [OPEN, ADD, step("03", "answer", 3, target_id="q1", predecessors=["02"])],
    state(
        blocks=[block(items=[item(status="answered", answer_evidence=[EV])])],
        processed_through=1000,
    ),
)
R = step("02", "add_recommendation", 2, recommendation=rec())
emit(
    "07-empfehlung-getrennt",
    "Empfehlungen erscheinen nie von selbst im Verlauf",
    [OPEN, R],
    state(blocks=[block()], recommendations=[rec()], processed_through=1000),
)
emit(
    "08-empfehlung-uebernahme",
    "Nur explizite Übernahme der Person schreibt belegten Verlauf",
    [
        OPEN,
        R,
        step(
            "03",
            "adopt_recommendation",
            3,
            author="person",
            evidence=[],
            target_id="r1",
            block_id="b1",
            item=item("t1", owner="Erfunden"),
            predecessors=["01", "02"],
        ),
    ],
    state(
        blocks=[block(items=[item("t1", "task", "Bericht gemeinsam prüfen")])],
        recommendations=[rec(status="adopted")],
        processed_through=1000,
    ),
    merge=True,
)
emit(
    "09-doppelte-id",
    "Identische Schritt-ID wird genau einmal angewandt",
    [OPEN, ADD, ADD],
    BASE,
    merge=True,
)
emit(
    "10-veraltete-epoche",
    "Übergabe erhält bestätigte Historie und sperrt spätere alte Schritte",
    [
        OPEN,
        takeover("handover", "phone", 2, {"pc": 1}),
        step("alt", "set_summary", 2, summary="Veraltet."),
    ],
    state(blocks=[block()], processed_through=1000, stale_epochs=1, rejected=1),
    [("alt", "veraltete_epoche")],
    merge=True,
)
emit(
    "11-offline-merge",
    "Offline-Schreiber übernimmt ausdrücklich und erhält PC-Historie",
    [
        OPEN,
        ADD,
        takeover("handover", "phone", 2, {"pc": 3}),
        step(
            "pc-change",
            "change",
            3,
            target_id="q1",
            item=item(text="PC-Frage?"),
            predecessors=["02"],
        ),
        step(
            "phone-change",
            "change",
            2,
            writer="phone",
            writer_epoch=2,
            target_id="q1",
            item=item(text="Telefon-Frage?"),
            predecessors=["02"],
        ),
    ],
    state(blocks=[block(items=[item(text="Telefon-Frage?")])], processed_through=1000),
    merge=True,
)
emit(
    "12-unbekanntes-ziel",
    "Unbekanntes Ziel verwirft den Schritt atomar",
    [step("x", "answer", 1, target_id="fehlt")],
    state(rejected=1),
    [("x", "unknown_target")],
)
agenda = [
    dict(
        id="a1",
        title="Bericht",
        appointment_id="termin-1",
        status="covered",
        evidence=[EV],
    ),
    dict(
        id="a2", title="Budget", appointment_id="termin-1", status="open", evidence=[EV]
    ),
    dict(
        id="a3", title="Spontan", appointment_id=None, status="unplanned", evidence=[EV]
    ),
]
as_ = [
    step(
        str(n), "set_agenda_status", n, target_id=a["id"], agenda=a, status=a["status"]
    )
    for n, a in enumerate(agenda, 1)
]
as_[2]["status"] = "covered"  # Cannot promote an unplanned point.
emit(
    "13-agenda",
    "Terminherkunft bestimmt geplant; spontaner Punkt bleibt nicht geplant",
    as_,
    state(agenda=agenda, processed_through=1000),
)
emit(
    "14-zuordnung-unbelegt",
    "Erfundene Person und Termin werden nicht gesetzt",
    [
        OPEN,
        step(
            "02",
            "add",
            2,
            block_id="b1",
            item=item("t1", "task", "Bericht", owner="Berta", due="Montag"),
            predecessors=["01"],
        ),
    ],
    state(
        blocks=[block(items=[item("t1", "task", "Bericht")])], processed_through=1000
    ),
)
# Complete v1 input, including a question before the first topic, every status,
# evidence-free legacy suggestion, original second times below a millisecond.
old_ev = dict(transcriptVersion=3, segmentId="alt", start=1.0001, end=2.125)
old_items = [
    dict(
        id="orphan",
        kind="open",
        text="Vorab?",
        owner=None,
        due=None,
        status="active",
        evidence=[old_ev],
        answerEvidence=[],
    ),
    dict(
        id="topic",
        kind="topic",
        text="Alt-Thema",
        owner=None,
        due=None,
        status="done",
        evidence=[old_ev],
        answerEvidence=[],
    ),
    dict(
        id="dec",
        kind="decision",
        text="Beschluss",
        owner=None,
        due=None,
        status="active",
        evidence=[old_ev],
        answerEvidence=[],
    ),
    dict(
        id="todo",
        kind="todo",
        text="Arbeit",
        owner="Alt",
        due="Gestern",
        status="done",
        evidence=[old_ev],
        answerEvidence=[],
    ),
    dict(
        id="open",
        kind="open",
        text="Frage?",
        owner=None,
        due=None,
        status="answerProposed",
        evidence=[old_ev],
        answerEvidence=[old_ev],
    ),
    dict(
        id="done",
        kind="open",
        text="Geklärt?",
        owner=None,
        due=None,
        status="done",
        evidence=[old_ev],
        answerEvidence=[old_ev],
    ),
    dict(
        id="sug",
        kind="suggestion",
        text="Idee",
        owner=None,
        due=None,
        status="active",
        evidence=[],
        answerEvidence=[],
    ),
]
v1 = dict(
    summary="Eins. Zwei. Drei. Vier. Fünf. Sechs.",
    items=old_items,
    transcriptVersion=3,
    processedThrough=2.125,
    tick=7,
    rejected=4,
)


def bits(n):
    return struct.pack(">d", n).hex()


def milliseconds(seconds):
    value = seconds * 1000
    whole = math.floor(value)
    return whole + (value - whole >= 0.5)


def archived_ref(r):
    return dict(
        transcript_version=r["transcriptVersion"],
        segment_id=r["segmentId"],
        start=milliseconds(r["start"]),
        end=milliseconds(r["end"]),
        start_seconds_bits=bits(r["start"]),
        end_seconds_bits=bits(r["end"]),
    )


archive = dict(
    summary=v1["summary"],
    items=[
        dict(
            id=i["id"],
            kind=i["kind"],
            text=i["text"],
            owner=i["owner"],
            due=i["due"],
            status=i["status"],
            evidence=[archived_ref(r) for r in i["evidence"]],
            answer_evidence=[archived_ref(r) for r in i["answerEvidence"]],
        )
        for i in old_items
    ],
    transcript_version=3,
    processed_through=2125,
    processed_through_seconds_bits=bits(2.125),
    tick=7,
    rejected=4,
)
ve = dict(transcript_version=3, segment_id="alt", start=1000, end=2125)
legacy_items = [
    item("dec", "decision", "Beschluss", evidence=[ve]),
    item(
        "todo",
        "task",
        "Arbeit",
        owner="Alt",
        due="Gestern",
        status="done",
        evidence=[ve],
    ),
    item(
        "open",
        "question",
        "Frage?",
        status="answer_proposed",
        evidence=[ve],
        answer_evidence=[ve],
    ),
    item(
        "done",
        "question",
        "Geklärt?",
        status="answered",
        evidence=[ve],
        answer_evidence=[ve],
    ),
]
old_state = state(
    summary="Eins. Zwei. Drei. Vier. Fünf.",
    summary_evidence=[ve],
    blocks=[
        block(
            "migration/without-topic",
            title="Ohne Thema",
            start=1000,
            evidence=[],
            items=[item("orphan", text="Vorab?", evidence=[ve])],
        ),
        block(
            "topic",
            title="Alt-Thema",
            start=1000,
            end=2125,
            status="closed",
            evidence=[ve],
            items=legacy_items,
        ),
    ],
    recommendations=[rec("sug", text="Idee", evidence=[])],
    transcript_version=3,
    processed_through=2125,
    rejected=4,
    legacy_v1=archive,
)
emit(
    "15-v1-alle-arten",
    "v1 öffnet vollständig; Originalstatus und exakte Zeitbits bleiben erhalten",
    [],
    old_state,
    initial=v1,
)
emit(
    "16-v1-wiederholbar",
    "Migration als idempotente Schrittfolge",
    [
        step(
            "migration/v1",
            "import_v1",
            1,
            writer="migration/v1",
            writer_epoch=0,
            author="person",
            evidence=[],
            legacy_v1=archive,
        )
    ]
    * 2,
    old_state,
    merge=True,
)
emit(
    "17-vorgaenger-fehlt",
    "Unbekannter Vorgänger verändert den Stand nicht",
    [step("x", "open_block", 1, block=block(), predecessors=["fehlt"])],
    state(rejected=1),
    [("x", "unknown_predecessor")],
)
emit(
    "18-kausaler-zyklus",
    "Zyklische Vorgänger werden verworfen",
    [
        step("a", "open_block", 1, block=block(), predecessors=["b"]),
        step("b", "open_block", 2, block=block("b2"), predecessors=["a"]),
    ],
    state(rejected=2),
    [("a", "causal_cycle"), ("b", "causal_cycle")],
    merge=True,
)
emit(
    "19-beleg-ungueltig",
    "Zeitbereich außerhalb des Segments ist kein Beleg",
    [step("x", "open_block", 1, block=block(), evidence=[dict(EV, end=1001)])],
    state(rejected=1),
    [("x", "invalid_evidence")],
)
emit(
    "20-kurzfassung-limit",
    "Sechster Satz wird atomar verworfen",
    [step("x", "set_summary", 1, summary="Eins. Zwei! Drei? Vier. Fünf. Sechs.")],
    state(rejected=1),
    [("x", "summary_too_long")],
)
emit(
    "21-verwerfen",
    "Person verwirft Empfehlung mit vorhandenen Belegen",
    [
        R,
        step(
            "03",
            "discard_recommendation",
            3,
            target_id="r1",
            author="person",
            evidence=[],
            predecessors=["02"],
        ),
    ],
    state(recommendations=[rec(status="discarded")], processed_through=1000),
)
emit(
    "22-modell-uebernahme-verboten",
    "Modell darf Empfehlung nicht selbst übernehmen",
    [R, step("03", "adopt_recommendation", 3, target_id="r1", predecessors=["02"])],
    state(recommendations=[rec()], processed_through=1000, rejected=1),
    [("03", "person_required")],
)
emit(
    "23-erledigen",
    "Person erledigt belegte Aufgabe",
    [
        OPEN,
        step(
            "02",
            "add",
            2,
            block_id="b1",
            item=item("t1", "task", "Bericht"),
            predecessors=["01"],
        ),
        step(
            "03",
            "complete",
            3,
            target_id="t1",
            author="person",
            evidence=[],
            predecessors=["02"],
        ),
    ],
    state(
        blocks=[block(items=[item("t1", "task", "Bericht", status="done")])],
        processed_through=1000,
    ),
)
emit(
    "24-aendern-ohne-beleg",
    "Änderung ohne Beleg behält den alten Text",
    [
        OPEN,
        ADD,
        step(
            "03",
            "change",
            3,
            target_id="q1",
            item=item(text="Erfunden?"),
            evidence=[],
            predecessors=["02"],
        ),
    ],
    dict(BASE, rejected=1),
    [("03", "missing_evidence")],
)
emit(
    "25-vorgaenger-verworfen",
    "Abhängiger Schritt übernimmt keine verworfene Basis",
    [
        step("a", "open_block", 1, block=block(), evidence=[]),
        step("b", "add", 2, block_id="b1", item=item(), predecessors=["a"]),
    ],
    state(rejected=2),
    [("a", "missing_evidence"), ("b", "rejected_predecessor")],
    merge=True,
)
emit(
    "26-json-sonderzeichen",
    "UTF-8, Steuerzeichen, Schrägstrich und Anführungszeichen sind bytegleich",
    [step("x", "set_summary", 1, summary='Äpfel / Öl „ja“ "gut"\n\t\\ Ende')],
    state(
        summary='Äpfel / Öl „ja“ "gut"\n\t\\ Ende',
        summary_evidence=[EV],
        processed_through=1000,
    ),
)
emit(
    "27-block-wieder-oeffnen",
    "Explizites Wiederöffnen erhält den Verlauf",
    [
        OPEN,
        ADD,
        step("03", "close_block", 3, target_id="b1", predecessors=["02"]),
        step("04", "open_block", 4, target_id="b1", predecessors=["03"]),
    ],
    BASE,
    merge=True,
)
emit(
    "28-agenda-aktualisieren",
    "Agenda-Status kann von offen nach behandelt wechseln",
    [
        as_[1],
        step(
            "4",
            "set_agenda_status",
            4,
            target_id="a2",
            status="covered",
            predecessors=["2"],
        ),
    ],
    state(agenda=[dict(agenda[1], status="covered")], processed_through=1000),
)
emit(
    "29-offene-frage-empfehlung",
    "Fragevorschlag wird erst durch Person zur Verlaufsfrage",
    [
        OPEN,
        step("02", "add_recommendation", 2, recommendation=rec(kind="open_question")),
        step(
            "03",
            "adopt_recommendation",
            3,
            author="person",
            evidence=[],
            target_id="r1",
            block_id="b1",
            item=item("q2"),
            predecessors=["01", "02"],
        ),
    ],
    state(
        blocks=[block(items=[item("q2", "question", "Bericht gemeinsam prüfen")])],
        recommendations=[rec(kind="open_question", status="adopted")],
        processed_through=1000,
    ),
)
emit(
    "30-erledigt-nicht-schmuggeln",
    "Status im Add-Payload ersetzt keinen Abschlussschritt",
    [
        OPEN,
        step(
            "02",
            "add",
            2,
            block_id="b1",
            item=item(status="answered"),
            predecessors=["01"],
        ),
    ],
    BASE,
)
emit(
    "31-verworfen-kette",
    "Verworfene Vorgänger werden transitiv erkannt, nicht als Zyklus",
    [
        step("a", "open_block", 1, block=block(), evidence=[]),
        step("b", "add", 2, block_id="b1", item=item(), predecessors=["a"]),
        step("c", "answer", 3, target_id="q1", predecessors=["b"]),
    ],
    state(rejected=3),
    [
        ("a", "missing_evidence"),
        ("b", "rejected_predecessor"),
        ("c", "rejected_predecessor"),
    ],
    merge=True,
)
emit(
    "32-import-und-epoche",
    "Alte Epochen verhindern den initialen v1-Importschritt nicht",
    [
        step(
            "migration/v1",
            "import_v1",
            1,
            writer="migration/v1",
            writer_epoch=0,
            author="person",
            evidence=[],
            legacy_v1=archive,
        ),
        step("alt", "set_summary", 1, summary="Alt.", writer_epoch=1),
        takeover("handover", "phone", 2, {"pc": 0}),
        step("neu", "set_summary", 2, summary="Neu.", writer="phone", writer_epoch=2),
    ],
    dict(old_state, summary="Neu.", summary_evidence=[EV], stale_epochs=1, rejected=5),
    [("alt", "veraltete_epoche")],
    merge=True,
)
emit(
    "33-doppelte-id-konflikt",
    "Widersprüchliche gleiche IDs wählen kanonisch kleinste Nutzlast",
    [
        step("x", "set_summary", 1, summary="Zwei."),
        step("x", "set_summary", 1, summary="Eins."),
    ],
    state(summary="Eins.", summary_evidence=[EV], processed_through=1000),
    merge=True,
)
emit(
    "34-modell-erledigt-ohne-beleg",
    "Modell allein kann keine Aufgabe erledigen",
    [
        OPEN,
        step(
            "02",
            "add",
            2,
            block_id="b1",
            item=item("t1", "task", "Bericht"),
            predecessors=["01"],
        ),
        step("03", "complete", 3, target_id="t1", evidence=[], predecessors=["02"]),
    ],
    state(
        blocks=[block(items=[item("t1", "task", "Bericht")])],
        processed_through=1000,
        rejected=1,
    ),
    [("03", "missing_evidence")],
)
decimal = 0.09999999999999999
decimal_ev = dict(transcriptVersion=1, segmentId="decimal", start=decimal, end=0.2)
decimal_item = dict(
    id="topic",
    kind="topic",
    text="Dezimalzeit",
    owner=None,
    due=None,
    status="active",
    evidence=[decimal_ev],
    answerEvidence=[],
)
decimal_v1 = dict(
    summary="Ein Satz.",
    items=[decimal_item],
    transcriptVersion=1,
    processedThrough=decimal,
    tick=0,
    rejected=0,
)
decimal_archive = dict(
    summary="Ein Satz.",
    items=[
        dict(
            id="topic",
            kind="topic",
            text="Dezimalzeit",
            owner=None,
            due=None,
            status="active",
            evidence=[archived_ref(decimal_ev)],
            answer_evidence=[],
        )
    ],
    transcript_version=1,
    processed_through=100,
    processed_through_seconds_bits=bits(decimal),
    tick=0,
    rejected=0,
)
decimal_ref = dict(transcript_version=1, segment_id="decimal", start=100, end=200)
emit(
    "35-v1-dezimal-rundung",
    "Dezimalzeiten werden auf beiden Plattformen korrekt in IEEE-754 gerundet",
    [],
    state(
        summary="Ein Satz.",
        summary_evidence=[decimal_ref],
        blocks=[block("topic", title="Dezimalzeit", start=100, evidence=[decimal_ref])],
        processed_through=100,
        legacy_v1=decimal_archive,
    ),
    initial=decimal_v1,
)
# This neighboring decimal also changes the rounded millisecond without float_roundtrip.
boundary = 0.09949999999999999
boundary_v1 = json.loads(json.dumps(decimal_v1))
boundary_v1["processedThrough"] = boundary
boundary_v1["items"][0]["evidence"][0]["start"] = boundary
boundary_archive = json.loads(json.dumps(decimal_archive))
boundary_archive.update(
    processed_through=99, processed_through_seconds_bits=bits(boundary)
)
boundary_archive["items"][0]["evidence"][0].update(
    start=99, start_seconds_bits=bits(boundary)
)
boundary_ref = dict(decimal_ref, start=99)
emit(
    "36-v1-millisekunden-grenze",
    "Parserrundung darf nicht aus 99 ms versehentlich 100 ms machen",
    [],
    state(
        summary="Ein Satz.",
        summary_evidence=[boundary_ref],
        blocks=[block("topic", title="Dezimalzeit", start=99, evidence=[boundary_ref])],
        processed_through=99,
        legacy_v1=boundary_archive,
    ),
    initial=boundary_v1,
)


emit(
    "37-pc-iphone-grenze",
    "Später PC-Inhalt bis Grenze bleibt; Personenschritt darüber wird gesperrt",
    [
        OPEN,
        ADD,
        takeover("handover", "iphone", 2, {"pc": 2}),
        step(
            "late-person",
            "answer",
            3,
            target_id="q1",
            author="person",
            evidence=[],
            predecessors=["02"],
        ),
    ],
    dict(BASE, rejected=1, stale_epochs=1),
    [("late-person", "veraltete_epoche")],
    merge=True,
)
emit(
    "38-zwei-uebernahmen",
    "Zweite Übergabe entfernt niemals schon bestätigte PC-Historie",
    [
        OPEN,
        ADD,
        takeover("h1", "iphone", 2, {"pc": 2}),
        step(
            "answer",
            "answer",
            2,
            writer="iphone",
            writer_epoch=2,
            author="person",
            evidence=[],
            target_id="q1",
            predecessors=["02", "h1"],
        ),
        takeover("h2", "tablet", 3, {"iphone": 2}, predecessors=["h1"]),
        step("late", "set_summary", 3, writer="iphone", writer_epoch=2, summary="Alt."),
    ],
    state(
        blocks=[block(items=[item(status="answered")])],
        processed_through=1000,
        rejected=1,
        stale_epochs=1,
    ),
    [("late", "veraltete_epoche")],
    merge=True,
)
emit(
    "39-konkurrierende-uebernahmen",
    "Kleinere Schreiber-ID gewinnt gleiche Epoche; Verlierer und Inhalt gesperrt",
    [
        OPEN,
        takeover("h-phone", "phone", 2, {"pc": 1}),
        takeover("h-iphone", "iphone", 2, {"pc": 1}),
        step(
            "loser", "set_summary", 2, writer="phone", writer_epoch=2, summary="Falsch."
        ),
        step(
            "winner",
            "set_summary",
            2,
            writer="iphone",
            writer_epoch=2,
            summary="Richtig.",
        ),
    ],
    state(
        blocks=[block()],
        summary="Richtig.",
        summary_evidence=[EV],
        processed_through=1000,
        rejected=2,
        stale_epochs=2,
    ),
    [("h-phone", "veraltete_epoche"), ("loser", "veraltete_epoche")],
    merge=True,
)
emit(
    "40-gleicher-schreiber-neue-epoche",
    "Auch eigener Epochenwechsel braucht Übergabe und erhält bestätigte Schritte",
    [
        OPEN,
        takeover("h", "pc", 2, {"pc": 1}),
        step("neu", "set_summary", 2, writer_epoch=2, summary="Neu."),
    ],
    state(
        blocks=[block()], summary="Neu.", summary_evidence=[EV], processed_through=1000
    ),
    merge=True,
)
for number, space, label, empty in [
    (41, "\u200b", "zero-width", False),
    (42, "\u00a0", "nbsp", True),
    (43, "\u3000", "ideographic", True),
]:
    emit(
        f"{number}-leerraum-{label}",
        "Feste White_Space-Menge für Titel und Satzteile",
        [
            step("open", "open_block", 1, block=block(title=space)),
            step(
                "summary",
                "set_summary",
                2,
                summary="Eins. Zwei. Drei. Vier. Fünf." + space,
            ),
        ],
        state(
            blocks=[] if empty else [block(title=space)],
            summary="Eins. Zwei. Drei. Vier. Fünf." + space if empty else "",
            summary_evidence=[EV] if empty else [],
            processed_through=1000,
            rejected=1,
        ),
        [("open", "invalid_payload")] if empty else [("summary", "summary_too_long")],
    )

nfd = "A\u0308"
for number, text, summary in [
    (
        44,
        "\u00a0" + nfd + ". Zwei. Drei. Vier. Fünf.\u3000\u200bSechs.",
        nfd + ". Zwei. Drei. Vier. Fünf.",
    ),
    (45, nfd * 501, nfd * 500),
]:
    legacy = dict(
        summary=text,
        items=[],
        transcriptVersion=1,
        processedThrough=0,
        tick=0,
        rejected=0,
    )
    archived = dict(
        summary=text,
        items=[],
        transcript_version=1,
        processed_through=0,
        processed_through_seconds_bits=bits(0),
        tick=0,
        rejected=0,
    )
    emit(
        f"{number}-v1-unicode-skalar",
        "Migration zählt Skalare und bewahrt NFD unverändert",
        [],
        state(summary=summary, legacy_v1=archived),
        initial=legacy,
    )
emit(
    "46-summary-skalar-grenze",
    "1001 Skalare werden abgelehnt, auch bei nur 501 Graphemen",
    [
        step("ok", "set_summary", 1, summary=nfd * 500),
        step("long", "set_summary", 2, summary=nfd * 500 + "x"),
    ],
    state(summary=nfd * 500, summary_evidence=[EV], processed_through=1000, rejected=1),
    [("long", "summary_too_long")],
)
emit(
    "47-ungueltige-uebergabe",
    "Modell und unbekannte Vorgänger dürfen keine Schreibsperre setzen",
    [
        OPEN,
        dict(takeover("model", "iphone", 2, {}), author="modell"),
        takeover("missing", "tablet", 3, {}, predecessors=["absent"]),
    ],
    state(blocks=[block()], processed_through=1000, rejected=2),
    [("model", "person_required"), ("missing", "unknown_predecessor")],
    merge=True,
)
emit(
    "48-epoche-null-sperrt-nicht",
    "Eine nicht steigende Übergabe darf die Anfangsautorität nicht verdrängen",
    [OPEN, takeover("zero", "iphone", 0, {})],
    state(blocks=[block()], processed_through=1000, rejected=1, stale_epochs=1),
    [("zero", "veraltete_epoche")],
    merge=True,
)
emit(
    "49-leerraum-alle-inhalte",
    "U+200B ist Inhalt, U+00A0 und U+3000 sind in allen Inhaltstypen leer",
    [
        OPEN,
        step("item", "add", 2, block_id="b1", item=item(text="\u200b")),
        step("empty-item", "add", 3, block_id="b1", item=item("q2", text="\u00a0")),
        step("rec", "add_recommendation", 4, recommendation=rec(text="\u200b")),
        step(
            "empty-rec",
            "add_recommendation",
            5,
            recommendation=rec("r2", text="\u3000"),
        ),
        step(
            "agenda",
            "set_agenda_status",
            6,
            target_id="a1",
            status="open",
            agenda=dict(agenda[0], title="\u200b"),
        ),
        step(
            "empty-agenda",
            "set_agenda_status",
            7,
            target_id="a2",
            status="open",
            agenda=dict(agenda[1], title="\u00a0\u3000"),
        ),
    ],
    state(
        blocks=[block(items=[item(text="\u200b")])],
        recommendations=[rec(text="\u200b")],
        agenda=[dict(agenda[0], title="\u200b", status="open")],
        processed_through=1000,
        rejected=3,
    ),
    [
        ("empty-item", "invalid_payload"),
        ("empty-rec", "invalid_payload"),
        ("empty-agenda", "invalid_payload"),
    ],
)
emit(
    "50-verlierer-bestaetigt-nichts",
    "Die Bestätigungsgrenze des Verlierers darf alte Schritte nicht freigeben",
    [
        OPEN,
        ADD,
        takeover("h-phone", "phone", 2, {"pc": 99}),
        takeover("h-iphone", "iphone", 2, {"pc": 1}),
    ],
    state(blocks=[block()], processed_through=1000, rejected=2, stale_epochs=2),
    [("02", "veraltete_epoche"), ("h-phone", "veraltete_epoche")],
    merge=True,
)
emit(
    "51-epoche-ohne-uebergabe",
    "Eine höhere Epoche in gewöhnlichen Schritten erteilt kein Schreibrecht",
    [OPEN, step("rogue", "set_summary", 2, writer_epoch=2, summary="Falsch.")],
    state(blocks=[block()], processed_through=1000, rejected=1, stale_epochs=1),
    [("rogue", "veraltete_epoche")],
    merge=True,
)
emit(
    "52-uebergabe-abgelehnter-vorgaenger",
    "Übergabe mit Inhaltsvorgänger setzt keine rückwirkende Sperre",
    [
        OPEN,
        step("bad", "set_summary", 2, evidence=[], summary="Falsch."),
        takeover("h", "iphone", 2, {"pc": 2}, predecessors=["bad"]),
    ],
    state(blocks=[block()], processed_through=1000, rejected=2),
    [("bad", "missing_evidence"), ("h", "ungueltige_uebernahme")],
    merge=True,
)
emit(
    "53-uebergabe-muss-steigen",
    "Eine Übergabe mit gleicher Epoche verdrängt die bisherige Autorität nicht",
    [OPEN, takeover("h", "iphone", 1, {"pc": 1})],
    state(blocks=[block()], processed_through=1000, rejected=1, stale_epochs=1),
    [("h", "veraltete_epoche")],
    merge=True,
)
emit(
    "54-eigene-uebergabe-muss-steigen",
    "Auch beim selben Schreiber darf die Übergabe nicht in derselben Epoche bleiben",
    [OPEN, dict(takeover("h", "pc", 1, {"pc": 1}), sequence=2)],
    state(blocks=[block()], processed_through=1000, rejected=1, stale_epochs=1),
    [("h", "veraltete_epoche")],
    merge=True,
)
emit(
    "55-ungueltige-uebergabe-erteilt-nichts",
    "Eine kausal ungültige Anfangsübergabe erteilt auch implizit kein Schreibrecht",
    [
        takeover("h", "iphone", 2, {}, predecessors=["missing"]),
        step(
            "data", "set_summary", 2, writer="iphone", writer_epoch=2, summary="Falsch."
        ),
    ],
    state(rejected=2, stale_epochs=1),
    [("h", "unknown_predecessor"), ("data", "veraltete_epoche")],
    merge=True,
)

emit(
    "56-ungueltiger-sieger-gueltige-folge",
    "Ungültiges A darf B/2 und die von B abhängige Folgeübergabe C nicht sperren",
    [
        takeover("A", "a", 2, {}, predecessors=["missing"]),
        takeover("B", "b", 2, {}),
        step(
            "B/2",
            "set_summary",
            2,
            writer="b",
            writer_epoch=2,
            summary="B bestätigt.",
            predecessors=["B"],
        ),
        takeover("C", "c", 3, {"b": 2}, predecessors=["B"]),
    ],
    state(
        summary="B bestätigt.",
        summary_evidence=[EV],
        processed_through=1000,
        rejected=1,
    ),
    [("A", "unknown_predecessor")],
    merge=True,
)
emit(
    "57-uebergabe-sperrt-eigene-basis",
    "Inhaltsvorgänger sind auch bei gültigem Inhalt als Übergabebasis verboten",
    [OPEN, takeover("h", "iphone", 2, {}, predecessors=["01"])],
    state(blocks=[block()], processed_through=1000, rejected=1),
    [("h", "ungueltige_uebernahme")],
    merge=True,
)
emit(
    "58-kausale-epoche-muss-steigen",
    "Eine Übergabe darf nicht dieselbe Epoche wie ihr gültiger Vorgänger haben",
    [takeover("A", "a", 2, {}), takeover("B", "b", 2, {}, predecessors=["A"])],
    state(rejected=1, stale_epochs=1),
    [("B", "veraltete_epoche")],
    merge=True,
)
emit(
    "59-uebergabe-kausaler-zyklus",
    "Ein echter Vorgängerzyklus erteilt kein Schreibrecht",
    [
        takeover("h", "iphone", 2, {}, predecessors=["data"]),
        takeover("data", "tablet", 3, {}, predecessors=["h"]),
    ],
    state(rejected=2),
    [("h", "causal_cycle"), ("data", "causal_cycle")],
    merge=True,
)
emit(
    "60-folge-auf-verlierer-inhalt",
    "Auch Inhalt eines Wahlverlierers führt als Übergabevorgänger zu ungueltige_uebernahme",
    [
        takeover("A", "a", 2, {}),
        takeover("B", "b", 2, {}),
        step(
            "B/2",
            "set_summary",
            2,
            writer="b",
            writer_epoch=2,
            summary="Verlierer.",
            predecessors=["B"],
        ),
        takeover("C", "c", 3, {"b": 2}, predecessors=["B/2"]),
    ],
    state(rejected=3, stale_epochs=2),
    [
        ("B", "veraltete_epoche"),
        ("B/2", "veraltete_epoche"),
        ("C", "ungueltige_uebernahme"),
    ],
    merge=True,
)
emit(
    "61-gueltiger-uebergabevorgaenger-ohne-wahlsieg",
    "Kausale Gültigkeit einer Übergabe ist unabhängig von ihrem Wahlsieg",
    [
        takeover("A", "a", 2, {}),
        takeover("B", "b", 2, {}),
        takeover("C", "c", 3, {}, predecessors=["B"]),
    ],
    state(rejected=1, stale_epochs=1),
    [("B", "veraltete_epoche")],
    merge=True,
)


emit(
    "62-bestaetigter-inhalt-unabhaengige-autoritaet",
    "A gewinnt Epoche 2; verworfenes B/2 mit demselben Block X darf A/3 und C nicht beeinflussen",
    [
        takeover("A", "a", 2, {}),
        takeover("B", "b", 2, {}),
        step(
            "B/2",
            "open_block",
            2,
            writer="b",
            writer_epoch=2,
            block=block("X"),
            predecessors=["B"],
        ),
        step(
            "A/3",
            "open_block",
            3,
            writer="a",
            writer_epoch=2,
            block=block("X"),
            predecessors=["A"],
        ),
        takeover("C", "c", 3, {"a": 3}, predecessors=["A"]),
    ],
    state(blocks=[block("X")], processed_through=1000, rejected=2, stale_epochs=2),
    [("B", "veraltete_epoche"), ("B/2", "veraltete_epoche")],
    merge=True,
)

emit(
    "63-ungueltige-uebernahme-transitiv",
    "Ein Inhaltsvorgänger macht auch davon abhängige Übergaben ungültig",
    [
        OPEN,
        takeover("A", "a", 2, {}, predecessors=["01"]),
        takeover("B", "b", 3, {}, predecessors=["A"]),
    ],
    state(blocks=[block()], processed_through=1000, rejected=2),
    [("A", "ungueltige_uebernahme"), ("B", "rejected_predecessor")],
    merge=True,
)
emit(
    "64-mehrere-uebernahmevorgaenger",
    "Die Epoche muss gegenüber jedem Übergabevorgänger streng steigen",
    [
        takeover("A", "a", 2, {}),
        takeover("B", "b", 3, {}, predecessors=["A"]),
        takeover("C", "c", 3, {}, predecessors=["A", "B"]),
        takeover("D", "d", 4, {}, predecessors=["C"]),
    ],
    state(rejected=2, stale_epochs=1),
    [("C", "veraltete_epoche"), ("D", "rejected_predecessor")],
    merge=True,
)
emit(
    "65-uebernahmewahl-schritt-id",
    "Bei gleicher Schreiber-ID entscheidet die Schritt-ID, nicht die Nummer",
    [
        OPEN,
        dict(takeover("A", "phone", 2, {"pc": 1}), sequence=9),
        takeover("Z", "phone", 2, {}),
    ],
    state(blocks=[block()], processed_through=1000, rejected=1, stale_epochs=1),
    [("Z", "veraltete_epoche")],
    merge=True,
)
