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
    "Höchste Epoche sperrt alte Schritte, auch bei späterer Ankunft",
    [OPEN, step("neu", "open_block", 1, writer_epoch=2, block=block("b2"))],
    state(blocks=[block("b2")], processed_through=1000, stale_epochs=1, rejected=1),
    [("01", "stale_epoch")],
    merge=True,
)
emit(
    "11-offline-merge",
    "Kausal zuerst, danach feste Ordnung bei zwei Offline-Schreibern",
    [
        OPEN,
        ADD,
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
            1,
            writer="phone",
            target_id="q1",
            item=item(text="Telefon-Frage?"),
            predecessors=["02"],
        ),
    ],
    state(blocks=[block(items=[item(text="PC-Frage?")])], processed_through=1000),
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
        step("neu", "set_summary", 1, summary="Neu.", writer_epoch=2),
    ],
    dict(old_state, summary="Neu.", summary_evidence=[EV], stale_epochs=1, rejected=5),
    [("alt", "stale_epoch")],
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
