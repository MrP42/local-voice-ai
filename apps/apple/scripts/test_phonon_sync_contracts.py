"""Offline-S2-Vertrag; Swift-Verhalten wird separat mit XCTest geprüft."""
import hashlib
import json
import subprocess
from pathlib import Path
import unittest
from test_reading_page_project import selected_sources

ROOT = Path(__file__).resolve().parents[3]
CORE = ROOT / "apps/apple/VoiceCore/Sources/VoiceCore/Ablage"


def vector(header=None, padded=True):
    # Kopf wie Rust sample_voice_bytes; ausschließlich synthetische Null-Tensorbytes.
    if header is None:
        header = (b'{"emb":{"dtype":"F32","shape":[1,125,512],'
                  b'"data_offsets":[0,256000]},"__metadata__":{"sig":"ba7a5a45","epoch":"300"}}')
    if padded:
        header += b" " * (-len(header) % 8)
    return len(header).to_bytes(8, "little") + header + bytes(256000)


class PhononVertrag(unittest.TestCase):
    maxDiff = 300

    def test_merge_regel_mit_gegenprobe_610babca(self):
        # Quellvertrag, kein Ersatz für die Verhaltenstests in XCTest.
        path = "apps/apple/VoiceCore/Sources/VoiceCore/Ablage/AblageZusammenfuehren.swift"
        source = (ROOT / path).read_text(encoding="utf-8")
        baseline = subprocess.run(
            ["git", "show", "610babcaf79fd4c5fffaba786fef2dfee42445b1:" + path],
            cwd=ROOT, check=True, stdout=subprocess.PIPE).stdout.decode("utf-8")

        def rang(candidate):
            self.assertIn('if key.hasPrefix("phonon_emb_")', candidate)
            self.assertIn('let projektion = felder.count > 2 ? felder[2] : .null', candidate)
            self.assertIn('let rang = [text(felder.first), text(felder.dropFirst().first),', candidate)
            self.assertIn('text(projektion["revision"]), text(projektion["sha256"])]', candidate)
            self.assertIn('return rang.map { Array($0.utf8) } + [value.kanonisch()]', candidate)
            self.assertIn('extraRang(m.key, alt.value).lexicographicallyPrecedes(extraRang(m.key, m.value)', candidate)

        def kappung(candidate):
            self.assertIn('static let MAX_PLAINTEXT = 3 * 1024 * 1024', candidate)
            self.assertIn('limit: Int = MAX_PLAINTEXT', candidate)
            self.assertIn('d.extra.filter { $0.key.hasPrefix("phonon_emb_") }', candidate)
            self.assertIn('.sorted { AblageBytes.compare($0.key, $1.key) > 0 }', candidate)
            self.assertIn('if d.kanonischeNutzlast(ordnen: false).count <= limit { break }', candidate)
            self.assertIn('d.extra.removeAll { AblageBytes.equal($0.key, feld.key) }', candidate)
            datei = candidate.split('public static func zusammenfuehrenDatei', 1)[1].split('// MARK: Ordner', 1)[0]
            self.assertIn('phononEmbBegrenzen(&aus)', datei)
            self.assertIn('return aus', datei)

        for check in [rang, kappung]:
            check(source)
            with self.assertRaises(AssertionError):
                check(baseline)

        rust = (ROOT / "apps/local-voice/src-tauri/src/ablage/zusammenfuehren.rs").read_text(encoding="utf-8")
        swift = (ROOT / "apps/apple/VoiceCore/Tests/VoiceCoreTests/AblageZusammenfuehrenTests.swift").read_text(encoding="utf-8")
        self.assertIn('s(&v[0]), s(&v[1]), s(&v[2]["revision"]), s(&v[2]["sha256"]), v.to_string()', rust)
        # Seit 21f2429a3: nur DE/EN, Deutsch hat Vorrang, eigene 1-MB-Stimmgrenze.
        def rust_kappung(candidate):
            self.assertIn('pub const PHONON_MAX_PLAINTEXT: usize = 1_000_000;', candidate)
            self.assertIn('pub const PHONON_EMB_MODELLE: [&str; 2] = ["phonon-40m-de", "phonon-31m-en"];', candidate)
            body = candidate.split('pub fn phonon_emb_begrenzen(', 1)[1].split('\n}\n', 1)[0]
            self.assertIn('d.extra.retain(|k, _| k.strip_prefix("phonon_emb_")', body)
            self.assertIn('.is_none_or(|id| PHONON_EMB_MODELLE.contains(&id))', body)
            self.assertIn('for id in PHONON_EMB_MODELLE.into_iter().rev()', body)
            self.assertIn('if serde_json::to_vec(d).is_ok_and(|b| b.len() <= limit) { break; }', body)
            self.assertIn('d.extra.remove(&format!("phonon_emb_{id}"))', body)

        rust_kappung(rust)
        for marker in ['1_000_000', '["phonon-40m-de", "phonon-31m-en"]',
                       '.is_none_or(|id| PHONON_EMB_MODELLE.contains(&id))',
                       '.rev()', 'b.len() <= limit', 'd.extra.remove(&format!("phonon_emb_{id}"))']:
            with self.subTest(marker=marker), self.assertRaises(AssertionError):
                rust_kappung(rust.replace(marker, 'ENTFERNT'))
        for fixture in ['"A".repeat(600_000)', 'let limit = 1_000_000;',
                        'assert!(m.extra.contains_key("phonon_emb_phonon-40m-de"))',
                        'assert!(!m.extra.contains_key("phonon_emb_phonon-31m-en"))']:
            self.assertIn(fixture, rust)
        # Swift begrenzt weiterhin generisch nach Schlüsseln auf 3 MiB.
        for fixture in ['600 * 512 * 4 / 3 * 4', '3 * 1024 * 1024', 'phonon_emb_de', 'phonon_emb_en']:
            self.assertIn(fixture, swift)
        collect = (ROOT / "apps/local-voice/src-tauri/src/sync/collect.rs").read_text(encoding="utf-8")
        self.assertIn('pub const MAX_PLAINTEXT: usize = 3 * 1024 * 1024;', collect)

    def test_fehlendes_emb_spaeterer_stand_mit_gegenproben(self):
        merge = (CORE / "AblageZusammenfuehren.swift").read_text(encoding="utf-8")
        storage = (CORE / "PhononStimmenSpeicher.swift").read_text(encoding="utf-8")
        # Der unveränderte XCTest nutzt dieselbe fas: Die alte SHA ist größer,
        # darf aber nicht vor dem neueren Zeitstand gewinnen (Revision 2 und 3).
        old = vector()
        new = old[:-1] + b"\x01"
        self.assertGreater(hashlib.sha256(old).hexdigest(), hashlib.sha256(new).hexdigest())

        def check_merge(candidate):
            body = candidate.split('static func fassungVereinigen(', 1)[1].split('var jeRev:', 1)[0]
            self.assertIn('let rangA = (a.typ == "lvstimme" ? 1 : 0, a.typ == "lvstimme" ? a.zeit : 0)', body)
            self.assertIn('let rangB = (b.typ == "lvstimme" ? 1 : 0, b.typ == "lvstimme" ? b.zeit : 0)', body)
            self.assertIn('rangA == rangB ? (AblageOrdnung.vergleiche(a, b) >= 0 ? a : b)', body)
            self.assertIn(': (rangA > rangB ? a : b)', body)

        check_merge(merge)
        with self.assertRaises(AssertionError):
            check_merge(merge.replace('rangA > rangB', 'rangA < rangB'))
        with self.assertRaises(AssertionError):
            check_merge(merge.replace('a.typ == "lvstimme" ? 1 : 0', '0'))

        # Quellvertrag für dieselbe Rust-Regel; Verhalten prüft der Rust-Test.
        rust = (ROOT / "apps/local-voice/src-tauri/src/ablage/zusammenfuehren.rs").read_text(encoding="utf-8")

        def check_rust(candidate):
            body = candidate.split('fn fassung_vereinigen(', 1)[1].split('let mut je_rev:', 1)[0]
            self.assertIn('let rang_a = (a.typ == "lvstimme", if a.typ == "lvstimme" { a.zeit } else { 0 }, a);', body)
            self.assertIn('let rang_b = (b.typ == "lvstimme", if b.typ == "lvstimme" { b.zeit } else { 0 }, b);', body)
            self.assertIn('if rang_a >= rang_b { a.clone() } else { b.clone() }', body)

        check_rust(rust)
        with self.assertRaises(AssertionError):
            check_rust(rust.replace('rang_a >= rang_b', 'rang_a <= rang_b'))
        with self.assertRaises(AssertionError):
            check_rust(rust.replace('a.typ == "lvstimme",', 'false,'))

        # Tatsächlicher alter Sonderfall aus dem Review-Kopf muss beide Verträge verletzen.
        for path, check in [
            ("apps/apple/VoiceCore/Sources/VoiceCore/Ablage/AblageZusammenfuehren.swift", check_merge),
            ("apps/local-voice/src-tauri/src/ablage/zusammenfuehren.rs", check_rust),
        ]:
            baseline = subprocess.run(
                ["git", "show", "eb48bd19:" + path], cwd=ROOT, check=True,
                stdout=subprocess.PIPE).stdout.decode("utf-8")
            with self.assertRaises(AssertionError):
                check(baseline)

        def check_storage(candidate):
            self.assertIn('if embeddings.isEmpty { continue }', candidate)
            self.assertIn('catch { idx.verworfen.insert(fp) }', candidate)
            self.assertIn('catch { idx.verworfen.insert(k.fingerprint); continue }', candidate)

        check_storage(storage)
        with self.assertRaises(AssertionError):
            check_storage(storage.replace('if embeddings.isEmpty { continue }',
                                          'if embeddings.isEmpty { idx.verworfen.insert(k.fingerprint); continue }'))
        for marker in ['catch { idx.verworfen.insert(fp) }',
                       'catch { idx.verworfen.insert(k.fingerprint); continue }']:
            with self.assertRaises(AssertionError):
                check_storage(storage.replace(marker, 'catch { continue }'))

    def test_transportgraeber_nur_fuer_eingang_mit_gegenprobe(self):
        source = (CORE / "PhononStimmenSpeicher.swift").read_text(encoding="utf-8")
        def check(candidate):
            local, incoming = candidate.split('var incoming:', 1)
            local = local.split('for e in idx.stimmen {', 1)[1]
            self.assertNotIn('tot(', local)
            self.assertIn('winners[k.uid] = k', local)
            for marker in ['tot(d.id, sammlung:', 'tot(d.ordner.wert, sammlung:']:
                self.assertIn(marker, incoming)
        check(source)
        with self.assertRaises(AssertionError):
            check(source.replace('winners[k.uid] = k',
                                 'if !tot(k.datei.id, sammlung: AblageLedger.sammlungDatei, z: z) { winners[k.uid] = k }', 1))
        with self.assertRaises(AssertionError):
            check(source.replace('tot(d.ordner.wert, sammlung:', 'entfernt(d.ordner.wert, sammlung:'))

    def test_s2_engine_einstiege_mit_gegenproben(self):
        engine = (ROOT / "apps/apple/iPhone/Library/PhononEngine.swift").read_text(encoding="utf-8")
        sync = (ROOT / "apps/apple/iPhone/Library/AblageSync.swift").read_text(encoding="utf-8")
        checks = [(engine, 'PhononStimmenInjektion.abgleichen(wurzel:'),
                  (engine, 'PhononStimmenInjektion.stimmen(in: target)'),
                  (engine, 'if generation == modelGeneration { loaded = (language, tts) }'),
                  (engine, 'loaded = nil; loading_ = nil'),
                  (engine, 'cache = SentenceAudioCache()'),
                  (engine, 'if revision == stimmenRevision { break }'),
                  (sync, 'await PhononEngine.shared.stimmenAktualisieren()')]
        for source, marker in checks:
            def check(candidate):
                self.assertTrue(marker in candidate, marker)
            check(source)
            with self.assertRaises(AssertionError):
                check(source.replace(marker, ''))
        invalidation = engine.split('private func invalidateModels()', 1)[1].split('\n    }', 1)[0]
        self.assertNotIn('shutdown', invalidation)
        self.assertNotIn('silence()', invalidation)
        self.assertNotIn('loading_?.task.cancel()', invalidation)
        read = engine.split('func read(voice name:', 1)[1].split('/// Erzeugen und Einreihen', 1)[0]
        def check_cache(source):
            self.assertLess(source.index('let cache = self.cache'), source.index('try await engine('))
            self.assertIn('cache: cache, next:', source)
        check_cache(read)
        with self.assertRaises(ValueError):
            check_cache(read.replace('let cache = self.cache', ''))

    def test_s2_ungepaddeter_kopf_mit_gegenproben(self):
        header = b'{"emb":{"dtype":"F32","shape":[1,125,512],"data_offsets":[0,256000]}}'
        self.assertEqual(len(header), 69)
        swift = (ROOT / "apps/apple/VoiceCore/Tests/VoiceCoreTests/PhononStimmenTests.swift").read_text(encoding="utf-8")
        self.assertEqual(swift.split('static let minimalHeader = #"', 1)[1].split('"#', 1)[0].encode(), header)
        def check(data, size, header_size):
            self.assertEqual(len(data), size)
            length = int.from_bytes(data[:8], "little")
            self.assertEqual(length, header_size)
            tensor = json.loads(data[8:8 + length])["emb"]
            self.assertEqual(tensor, {"dtype": "F32", "shape": [1, 125, 512], "data_offsets": [0, 256000]})
            self.assertEqual(len(data) - 8 - length, 256000)
        unpadded = vector(header, padded=False)
        check(unpadded, 256077, 69)
        check(vector(header), 256080, 72)
        check(vector(header + b"    ", padded=False), 256081, 73)
        check(vector(), 256128, 120)
        with self.assertRaises(AssertionError):
            check(vector(header), 256077, 69)
        with self.assertRaises(AssertionError):
            check(unpadded[:-1], 256076, 69)

    def test_s2_projektquellen_mit_gegenprobe(self):
        source = (ROOT / "apps/apple/scripts/generate_project.py").read_text(encoding="utf-8")
        for name in ['AblageSystem', 'PhononStimme', 'PhononStimmenSpeicher', 'PhononStimmenInjektion']:
            path = 'VoiceCore/Sources/VoiceCore/Ablage/' + name + '.swift'
            self.assertEqual(selected_sources(source, 'iphoneos').count(path), 1)
            self.assertNotIn(path, selected_sources(source, 'watchos'))
            with self.assertRaises(AssertionError):
                self.assertIn(path, selected_sources(source.replace("'" + name + "'", "'Entfernt'"), 'iphoneos'))

    def test_vektor(self):
        sha = hashlib.sha256(vector()).hexdigest()
        self.assertEqual(len(vector()), 256128)
        for path in [ROOT / "apps/apple/VoiceCore/Tests/VoiceCoreTests/PhononStimmenTests.swift",
                     ROOT / "apps/local-voice/src-tauri/src/sync/phonon_tests.rs"]:
            self.assertIn(sha, path.read_text(encoding="utf-8"))
        swift = (ROOT / "apps/apple/VoiceCore/Tests/VoiceCoreTests/PhononStimmenTests.swift").read_text(encoding="utf-8")
        swift_header = swift.split('static let header = #"', 1)[1].split('"#', 1)[0]
        rust = (ROOT / "apps/local-voice/src-tauri/src/managers/tts/phonon_voices.rs").read_text(encoding="utf-8")
        template = rust.split('pub(crate) fn sample_voice_bytes', 1)[1].split('r#"', 1)[1].split('"#', 1)[0]
        rust_header = template.replace('{t}', '125').replace('{}', '256000').replace('{{', '{').replace('}}', '}')
        self.assertEqual(swift_header, rust_header.replace("speaker_wavs", "emb").replace("[1,512,125]", "[1,125,512]"))
        length = int.from_bytes(vector()[:8], 'little')
        self.assertEqual(vector()[8:8 + length].rstrip(b' '), swift_header.encode())

    def test_einstieg_mit_gegenprobe(self):
        text = (CORE / "AblageLauf.swift").read_text(encoding="utf-8")
        line = "try await PhononStimmenSpeicher.abgleichen("
        def check(source):
            self.assertIn(line, source)
            self.assertLess(source.index("ordnergraeber(zustand:"), source.index(line))
            self.assertLess(source.index(line), source.index("try await herunterladen("))
        check(text)
        with self.assertRaises(AssertionError):
            check(text.replace(line, ""))

    def test_sicht_mit_gegenprobe(self):
        text = (CORE / "AblageAnzeige.swift").read_text(encoding="utf-8")
        def check(source):
            self.assertIn("AblageSystem.datei", source)
            self.assertIn("AblageSystem.ordner", source)
        check(text)
        with self.assertRaises(AssertionError):
            check(text.replace("AblageSystem.", "Entfernt."))

    def test_lf_und_keine_logs(self):
        paths = [CORE / name for name in ["AblageSystem.swift", "PhononStimme.swift", "PhononStimmenSpeicher.swift",
                                         "AblageAnzeige.swift", "AblageDownloads.swift", "AblageLauf.swift", "AblageSpeicher.swift"]]
        paths += [CORE / "PhononStimmenInjektion.swift", ROOT / "apps/apple/iPhone/Library/PhononEngine.swift",
                  CORE / "AblageZusammenfuehren.swift",
                  ROOT / "apps/apple/VoiceCore/Tests/VoiceCoreTests/AblageZusammenfuehrenTests.swift",
                  ROOT / "apps/apple/scripts/generate_project.py", ROOT / "apps/apple/iPhone/Library/AblageSync.swift",
                  ROOT / "apps/apple/VoiceCore/Tests/VoiceCoreTests/PhononStimmenTests.swift",
                  ROOT / "apps/local-voice/src-tauri/src/ablage/zusammenfuehren.rs",
                  ROOT / "apps/local-voice/src-tauri/src/sync/phonon_tests.rs", Path(__file__)]
        for path in paths:
            # core.autocrlf darf den Checkout umsetzen; der Vertrag gilt für
            # die gespeicherten Bytes im Index (auch vor einem Commit).
            data = subprocess.run(
                ["git", "show", ":" + path.relative_to(ROOT).as_posix()],
                cwd=ROOT, check=True, stdout=subprocess.PIPE).stdout
            self.assertFalse(b"\r" in data, str(path.relative_to(ROOT)))
        for name in ["AblageSystem.swift", "PhononStimme.swift", "PhononStimmenSpeicher.swift"]:
            data = (CORE / name).read_bytes()
            self.assertNotIn(b"print(", data)
            self.assertNotIn(b"Logger", data)

    def test_katalogreservierung_mit_gegenprobe(self):
        text = (CORE / "PhononStimmenSpeicher.swift").read_text(encoding="utf-8")
        entries = json.loads((ROOT / "apps/local-voice/src-tauri/src/catalog/catalog.json").read_text(encoding="utf-8"))["models"]
        expected = set()
        for e in entries:
            if e.get("purpose") == "phonon-voice":
                expected.add(Path(e["voice"]["filename"]).stem.lower())
                expected.add(e["voice"]["name"].replace(" ", "-").lower())
        def check(source):
            actual = set(source.split('static let katalogNamen = """', 1)[1].split('"""', 1)[0].lower().split())
            self.assertEqual(expected, actual)
        check(text)
        with self.assertRaises(AssertionError):
            check(text.replace("Nele ", ""))

    def test_pruefregeln_und_atomare_reihenfolge_mit_gegenproben(self):
        validation = (CORE / "PhononStimme.swift").read_text(encoding="utf-8")
        storage = (CORE / "PhononStimmenSpeicher.swift").read_text(encoding="utf-8")
        checks = [
            (validation, '(minBytes...maxBytes).contains(bytes.count)'),
            (validation, 'AblageKrypto.sha256Hex(bytes) == sha256'),
            (validation, 'shape[1] > 0, shape[1] <= 1024'),
            (validation, 'guard s.0 == end'),
            (validation, 'idGueltig(id), idGueltig(nameID)'),
            (validation, 'd.id == AblageSystem.kennung'),
            (validation, 'if updated != b.updated'),
            (validation, 'if fassung.blob != b.fassung.blob'),
        ]
        for source, marker in checks:
            def check(candidate):
                self.assertTrue(marker in candidate, marker)
            check(source)
            with self.assertRaises(AssertionError):
                check(source.replace(marker, ""))
        def atomic(source):
            self.assertLess(source.index('try Data(emb.bytes).write(to: wurzel.appendingPathComponent(blobName(k, sha256: emb.sha256)), options: .atomic)'),
                            source.index('try encoder.encode(idx).write'))
            self.assertLess(source.index('try encoder.encode(idx).write'), source.index('try fm.removeItem(at: url)'))
        atomic(storage)
        with self.assertRaises(ValueError):
            atomic(storage.replace('try Data(emb.bytes).write(to: wurzel.appendingPathComponent(blobName(k, sha256: emb.sha256)), options: .atomic)', ''))

    def test_kontowechsel_abmelden_und_originalschutz_mit_gegenproben(self):
        sources = [
            ((CORE / "AblageSpeicher.swift").read_text(encoding="utf-8"),
             'try? PhononStimmenInjektion.abgleichen(wurzel: stimmenWurzel)'),
            ((CORE / "AblageDownloads.swift").read_text(encoding="utf-8"),
             'guard !AblageSystem.datei(dat, in: z.bestand)'),
            ((ROOT / "apps/apple/iPhone/Library/AblageSync.swift").read_text(encoding="utf-8"),
             'AblageSpeicher(wurzel: root, stimmenWurzel: stimmen)'),
        ]
        for source, marker in sources:
            def check(candidate):
                self.assertTrue(marker in candidate, marker)
            check(source)
            with self.assertRaises(AssertionError):
                check(source.replace(marker, ''))


if __name__ == "__main__":
    unittest.main()
