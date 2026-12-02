import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import test from "node:test";

const workspace = readFileSync(new URL("../src/components/settings/meetings/RecWorkspace.tsx", import.meta.url), "utf8");

// Die echte Einhaengebedingung ausfuehren. Ein passiver Effekt bzw. dessen
// Zustandsaenderung darf hinter dem naechsten Schliessen zurueckbleiben.
const checkMount = (source) => {
  const gate = source.match(/  const (?:\[chatSeen, setChatSeen\]|chatSeen) = [\s\S]*?(?=  \/\/ Das Feld selbst)/)?.[0];
  assert.ok(gate, "Einhaengebedingung des Chats fehlt");
  for (const firstTab of ["notes", "chat"]) {
    const seen = { current: firstTab === "chat" };
    const render = (rightTab, askOpen) => runInNewContext(`${gate}\nchatMounted`, {
      rightTab, askOpen,
      useRef: () => seen,
      useState: () => [firstTab === "chat", () => {}],
      useEffect: () => {},
    });
    assert.equal(render(firstTab, false), firstTab === "chat");
    assert.equal(render(firstTab, true), true);
    assert.equal(render("notes", false), true, "Schliessen darf den Editor auch vor dem passiven Effekt nicht aushaengen");
    assert.equal(render("notes", true), true);
    assert.equal(render("ai", false), true);
  }
};

test("Fragen bleiben nach schnellem Oeffnen und Schliessen eingehaengt", () => checkMount(workspace));

test("Gegenprobe: passive Merkung kann den Fragenentwurf aushaengen", () => {
  const broken = workspace.replace(
    /  const chatSeen = useRef[\s\S]*?  const chatMounted = chatSeen.current;/,
    '  const [chatSeen, setChatSeen] = useState(rightTab === "chat");\n' +
    '  const chatMounted = chatSeen || rightTab === "chat" || askOpen;\n' +
    '  useEffect(() => {\n    if (rightTab === "chat" || askOpen) setChatSeen(true);\n  }, [rightTab, askOpen]);',
  );
  assert.notEqual(broken, workspace, "Gegenprobe muss die passive Merkung wiederherstellen");
  assert.throws(() => checkMount(broken), /Schliessen darf den Editor/);
});
