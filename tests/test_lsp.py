"""Tests du serveur LSP Kora (`kora lsp`) : JSON-RPC 2.0 sur stdin/stdout.

Stdlib uniquement. Verifie : initialize, didOpen/didChange/didClose + publishDiagnostics
(E0001 lexer, E0002 parseur, E0302/E0303/E0312 semantique, E0222 extern "C"), hover,
completion, formatting, methode inconnue (-32601), shutdown/exit (code 0) et exit sans
shutdown (code 1).
"""
import json
import os
import subprocess
import sys
import threading

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KORA = next(
    (p for p in (
        os.environ.get("KORA_BIN"),
        os.path.join(ROOT, "kora", "target", "release", "kora.exe"),
        os.path.join(ROOT, "bin", "kora.exe"),
        os.path.join(ROOT, "kora", "target", "release", "kora"),
        os.path.join(ROOT, "bin", "kora"),
    ) if p and os.path.exists(p)),
    os.path.join(ROOT, "bin", "kora.exe"),
)

TIMEOUT = 30
results = {"pass": 0, "fail": 0}
failures = []


def check(name, cond, detail=""):
    if cond:
        results["pass"] += 1
        print(f"PASS {name:<26} | {detail}")
    else:
        results["fail"] += 1
        failures.append(name)
        print(f"FAIL {name:<26} | {detail}")


class Lsp:
    def __init__(self, timeout=TIMEOUT):
        self.p = subprocess.Popen(
            [KORA, "lsp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, bufsize=0,
        )
        self.stash = []
        self.timer = threading.Timer(timeout, self._kill)
        self.timer.daemon = True
        self.timer.start()

    def _kill(self):
        try:
            self.p.kill()
        except Exception:
            pass

    def send(self, obj):
        data = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        self.p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(data) + data)
        self.p.stdin.flush()

    def notify(self, method, params):
        self.send({"jsonrpc": "2.0", "method": method, "params": params})

    def recv(self):
        headers = {}
        while True:
            line = self.p.stdout.readline()
            if not line:
                return None
            line = line.decode("ascii", errors="replace").strip()
            if not line:
                break
            if ":" in line:
                k, v = line.split(":", 1)
                headers[k.strip().lower()] = v.strip()
        n = int(headers.get("content-length", "0"))
        body = self.p.stdout.read(n)
        if len(body) != n:
            return None
        msg = json.loads(body.decode("utf-8"))
        if msg.get("jsonrpc") != "2.0":
            raise RuntimeError(f"jsonrpc invalide: {msg!r}")
        return msg

    def request(self, rid, method, params):
        self.send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        while True:
            m = self.recv()
            if m is None:
                raise RuntimeError("EOF avant la reponse")
            if "method" in m and "id" not in m:
                self.stash.append(m)
                continue
            if m.get("id") == rid:
                return m

    def wait_notification(self, method):
        for i, m in enumerate(self.stash):
            if m.get("method") == method:
                return self.stash.pop(i)
        while True:
            m = self.recv()
            if m is None:
                raise RuntimeError("EOF avant la notification")
            if m.get("method") == method:
                return m
            self.stash.append(m)

    def diags_after_change(self, uri, text, version):
        self.notify("textDocument/didChange", {
            "textDocument": {"uri": uri, "version": version},
            "contentChanges": [{"text": text}],
        })
        note = self.wait_notification("textDocument/publishDiagnostics")
        assert note["params"]["uri"] == uri, note
        return note["params"]["diagnostics"]

    def close(self):
        self.timer.cancel()
        try:
            self.p.kill()
        except Exception:
            pass


def main():
    if not os.path.exists(KORA):
        print(f"kora introuvable: {KORA}")
        return 1
    print(f"Compilateur : {KORA}")
    lsp = Lsp()
    uri = "file:///C:/projet/test.kora"
    try:
        # 1. initialize
        init = lsp.request(1, "initialize", {"processId": None, "rootUri": None, "capabilities": {}})
        caps = (init.get("result") or {}).get("capabilities") or {}
        sync = caps.get("textDocumentSync") or {}
        ok = (
            caps.get("hoverProvider") is True
            and bool(caps.get("completionProvider"))
            and caps.get("documentFormattingProvider") is True
            and sync.get("openClose") is True
            and sync.get("change") == 1
            and (init.get("result") or {}).get("serverInfo", {}).get("name") == "kora-lsp"
        )
        check("initialize", ok, f"hover={caps.get('hoverProvider')} completion={bool(caps.get('completionProvider'))} formatting={caps.get('documentFormattingProvider')} sync={sync}")
        lsp.notify("initialized", {})

        # 2. didOpen valide -> aucun diagnostic
        good = 'fn helper(x: i64) -> i64\n    return x * 2\n\nfn main() !io\n    print(helper(3))\n'
        lsp.notify("textDocument/didOpen", {
            "textDocument": {"uri": uri, "languageId": "kora", "version": 1, "text": good},
        })
        note = lsp.wait_notification("textDocument/publishDiagnostics")
        d = note["params"]["diagnostics"]
        check("open_valid", note["params"]["uri"] == uri and d == [], f"{len(d)} diagnostic(s)")

        # 3. E0303 (type incompatible) + plage correcte
        bad_type = 'fn main() !io\n    let x: i64 = "abc"\n    print(x)\n'
        d = lsp.diags_after_change(uri, bad_type, 2)
        ok = len(d) == 1 and d[0]["code"] == "E0303" and d[0]["severity"] == 1 and d[0]["source"] == "kora" and d[0]["range"]["start"]["line"] == 1 and d[0]["range"]["end"]["line"] == 1
        check("diag_E0303", ok, f"{d[0]['code'] if d else '?'} ligne {d[0]['range']['start']['line'] + 1 if d else '?'} | {d[0]['message'][:60] if d else ''}")

        # 4. E0302 (fonction inconnue)
        d = lsp.diags_after_change(uri, 'fn main() !io\n    print(inconnue(1))\n', 3)
        check("diag_E0302", any(x["code"] == "E0302" for x in d), ", ".join(x["code"] for x in d))

        # 5. E0312 (effet !io manquant)
        d = lsp.diags_after_change(uri, 'fn main()\n    print(1)\n', 4)
        check("diag_E0312", any(x["code"] == "E0312" for x in d), ", ".join(x["code"] for x in d))

        # 6. E0102 / E0222 : FFI C (extern "C") verifiee par le LSP
        d = lsp.diags_after_change(uri, 'extern "C"\n    fn f(x: f64) -> i64\n\nfn main() !io !ffi\n    print(f(1))\n', 5)
        # La declaration invalide n'enregistre pas `f` : E0302 sur l'appel s'ajoute a E0222.
        ok = len(d) >= 1 and d[0]["code"] == "E0222" and d[0]["range"]["start"]["line"] == 1 and 1 in [x["range"]["start"]["line"] for x in d]
        check("diag_E0222", ok, f"{d[0]['code'] if d else '?'} | {d[0]['message'][:60] if d else ''}")
        d = lsp.diags_after_change(uri, 'extern "C"\n    fn strlen(s: str) -> i64\n\nfn main() !io !ffi\n    print(strlen("abc"))\n', 6)
        check("extern_valid", d == [], f"{len(d)} diagnostic(s)")

        # 7. E0001 : erreur lexicale (chaine non fermee)
        d = lsp.diags_after_change(uri, 'fn main() !io\n    print("abc\n', 7)
        check("diag_E0001", len(d) >= 1 and d[0]["code"] == "E0001", f"{d[0]['code'] if d else '?'} | {d[0]['message'][:50] if d else ''}")

        # 8. E0002 : erreur de syntaxe
        d = lsp.diags_after_change(uri, 'fn main() !io\n    let = 5\n', 8)
        check("diag_E0002", len(d) >= 1 and d[0]["code"] == "E0002", f"{d[0]['code'] if d else '?'} | {d[0]['message'][:50] if d else ''}")

        # 9. hover : fonction du document, builtin, blanc
        lsp.diags_after_change(uri, good, 9)
        h = lsp.request(10, "textDocument/hover", {"textDocument": {"uri": uri}, "position": {"line": 4, "character": 12}})
        v = ((h.get("result") or {}).get("contents") or {}).get("value", "")
        check("hover_fn", "fn helper" in v and "Fonction Kora" in v, v.replace("\n", " / ")[:70])
        h = lsp.request(11, "textDocument/hover", {"textDocument": {"uri": uri}, "position": {"line": 4, "character": 5}})
        v = ((h.get("result") or {}).get("contents") or {}).get("value", "")
        check("hover_builtin", "print(" in v, v.replace("\n", " / ")[:70])
        h = lsp.request(12, "textDocument/hover", {"textDocument": {"uri": uri}, "position": {"line": 1, "character": 0}})
        check("hover_blank", h.get("result") is None, repr(h.get("result")))

        # 10. completion : mots-cles, builtins, fonctions du document
        c = lsp.request(13, "textDocument/completion", {"textDocument": {"uri": uri}, "position": {"line": 4, "character": 10}})
        items = (c.get("result") or {}).get("items") or []
        labels = {it["label"] for it in items}
        ok = {"fn", "let", "extern", "print", "helper"} <= labels and all("kind" in it for it in items)
        check("completion", ok, f"{len(items)} items | fn={'fn' in labels} print={'print' in labels} helper={'helper' in labels}")

        # 11. formatting : kora fmt en TextEdit unique
        unformatted = 'fn main() !io\n    let x=1+2\n    print( x )\n'
        lsp.diags_after_change(uri, unformatted, 10)
        f = lsp.request(14, "textDocument/formatting", {"textDocument": {"uri": uri}, "options": {"tabSize": 4, "insertSpaces": True}})
        edits = f.get("result")
        ok = (
            isinstance(edits, list) and len(edits) == 1
            and "let x = 1 + 2" in edits[0]["newText"] and "print(x)" in edits[0]["newText"]
            and edits[0]["range"]["start"] == {"line": 0, "character": 0}
        )
        check("formatting", ok, repr(edits[0]["newText"][:50]) if isinstance(edits, list) and edits else repr(edits))
        # deja formate -> aucune edition
        lsp.diags_after_change(uri, good, 11)
        f = lsp.request(15, "textDocument/formatting", {"textDocument": {"uri": uri}, "options": {"tabSize": 4, "insertSpaces": True}})
        check("formatting_noop", f.get("result") == [], repr(f.get("result"))[:60])

        # 12. methode inconnue -> -32601
        u = lsp.request(16, "textDocument/definition", {"textDocument": {"uri": uri}, "position": {"line": 0, "character": 0}})
        err = u.get("error") or {}
        check("unknown_method", err.get("code") == -32601, f"code={err.get('code')} msg={err.get('message', '')[:40]}")

        # 13. didClose -> diagnostics vides
        lsp.notify("textDocument/didClose", {"textDocument": {"uri": uri}})
        note = lsp.wait_notification("textDocument/publishDiagnostics")
        check("didClose", note["params"]["diagnostics"] == [] and note["params"]["uri"] == uri, "diagnostics effaces")

        # 14. notification inconnue ignoree, puis requete suivante OK
        lsp.notify("$/setTrace", {"value": "off"})
        c = lsp.request(17, "textDocument/hover", {"textDocument": {"uri": uri}, "position": {"line": 0, "character": 0}})
        check("after_unknown_notif", c.get("result") is None and "error" not in c, "serveur toujours repondant")

        # 15. shutdown + exit -> code 0
        sh = lsp.request(18, "shutdown", None)
        check("shutdown", "result" in sh and sh["result"] is None, repr(sh.get("result")))
        lsp.notify("exit", None)
        try:
            rc = lsp.p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            rc = "TIMEOUT"
        check("exit_code", rc == 0, f"rc={rc}")
    finally:
        lsp.close()

    # 16. exit sans shutdown -> code 1 (convention LSP)
    lsp2 = Lsp()
    try:
        lsp2.request(1, "initialize", {"processId": None, "rootUri": None, "capabilities": {}})
        lsp2.notify("exit", None)
        try:
            rc = lsp2.p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            rc = "TIMEOUT"
        check("exit_without_shutdown", rc == 1, f"rc={rc}")
    finally:
        lsp2.close()

    # 17. stdin ferme sans exit -> arret propre (code 1, pas de blocage)
    lsp3 = Lsp()
    try:
        lsp3.p.stdin.close()
        try:
            rc = lsp3.p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            rc = "TIMEOUT"
        check("eof_clean_exit", rc in (0, 1), f"rc={rc}")
    finally:
        lsp3.close()

    print(f"\nResultat LSP: {results['pass']} PASS, {results['fail']} FAIL")
    if failures:
        print("Echecs : " + ", ".join(failures))
    return 0 if not failures else 1


if __name__ == "__main__":
    sys.exit(main())
