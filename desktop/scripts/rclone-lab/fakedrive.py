#!/usr/bin/env python3
"""A fake Google Drive v3 for a real rclone, behind an HTTPS proxy.

rclone runs with HTTPS_PROXY pointing here and SSL_CERT_FILE naming the
lab's own CA, so its Google Drive backend talks to this script as
www.googleapis.com. Every request is logged to requests.log, one JSON line
each. Usage: fakedrive.py <work dir> <port>, or fakedrive.py <work dir> 0 digest
to print the MD5 of the large file.

My Drive holds two report.txt files, a Doc, a form, the folder Docs, and
shortcuts to Docs, to the second report and to a deleted file. Docs holds
inner.txt, a shortcut back to Docs, and deep/big.bin (300 MiB, whose every
MiB names its own index, served slowly when <work dir>/big-delay holds a
number of seconds per MiB). A search (name or fullText) answers seven pages.
"""
import hashlib
import http.server
import json
import os
import re
import socketserver
import ssl
import sys
import threading
import time
import urllib.parse

HERE = sys.argv[1] if len(sys.argv) > 1 else "."
PORT = int(sys.argv[2]) if len(sys.argv) > 2 else 47200
LOCK = threading.Lock()

FOLDER = "application/vnd.google-apps.folder"
SHORTCUT = "application/vnd.google-apps.shortcut"
DOC = "application/vnd.google-apps.document"
FORM = "application/vnd.google-apps.form"
DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
MIB = 1024 * 1024
BIG = 300 * MIB
SEARCH_PAGES = 7


def content(file_id):
    return {
        "dupA": b"first report, the older one\n",
        "dupB": b"SECOND report: these are the bytes BoxBox must get\n" * 3,
        "inner1": b"inner text\n",
    }.get(file_id, b"")


def big_block(index):
    return index.to_bytes(8, "little") * (MIB // 8)


def big_chunk(offset, length):
    out = bytearray()
    while length > 0:
        index, within = divmod(offset, MIB)
        take = min(MIB - within, length)
        out += big_block(index)[within:within + take]
        offset += take
        length -= take
    return bytes(out)


def big_digest():
    digest = hashlib.md5()
    for index in range(BIG // MIB):
        digest.update(big_block(index))
    return digest.hexdigest()


def item(id, name, mime, parent, **extra):
    base = {"id": id, "name": name, "mimeType": mime, "parents": [parent], "modifiedTime": "2026-01-02T03:04:05.000Z", "createdTime": "2026-01-01T00:00:00.000Z", "trashed": False, "webViewLink": f"https://drive.google.com/file/d/{id}/view"}
    if mime not in (FOLDER, SHORTCUT) and not mime.startswith("application/vnd.google-apps."):
        data = content(id)
        base["size"] = str(len(data))
        base["md5Checksum"] = hashlib.md5(data).hexdigest()
    base.update(extra)
    return base


FILES = {
    "ROOT0": {"id": "ROOT0", "name": "My Drive", "mimeType": FOLDER, "parents": []},
    "fDocs": item("fDocs", "Docs", FOLDER, "ROOT0"),
    "dupA": item("dupA", "report.txt", "text/plain", "ROOT0", modifiedTime="2025-05-05T05:05:05.000Z"),
    "dupB": item("dupB", "report.txt", "text/plain", "ROOT0"),
    "gDoc1": item("gDoc1", "Plan", DOC, "ROOT0", exportLinks={DOCX: "https://www.googleapis.com/fake-export/gDoc1?as=docx", "application/pdf": "https://www.googleapis.com/fake-export/gDoc1?as=pdf"}),
    "gForm1": item("gForm1", "Survey", FORM, "ROOT0"),
    "sFolder1": item("sFolder1", "Docs link", SHORTCUT, "ROOT0", shortcutDetails={"targetId": "fDocs", "targetMimeType": FOLDER}),
    "sFile1": item("sFile1", "report link", SHORTCUT, "ROOT0", shortcutDetails={"targetId": "dupB", "targetMimeType": "text/plain"}),
    "sGone1": item("sGone1", "gone link", SHORTCUT, "ROOT0", shortcutDetails={"targetId": "deleted1", "targetMimeType": "text/plain"}),
    "inner1": item("inner1", "inner.txt", "text/plain", "fDocs"),
    "sLoop": item("sLoop", "back to Docs", SHORTCUT, "fDocs", shortcutDetails={"targetId": "fDocs", "targetMimeType": FOLDER}),
    "fDeep": item("fDeep", "deep", FOLDER, "fDocs"),
    "bigF": dict(item("bigF", "big.bin", "application/octet-stream", "fDeep"), size=str(BIG)),
}

EXPORT_FORMATS = {
    DOC: ["application/rtf", "application/vnd.oasis.opendocument.text", "text/html", "application/pdf", "application/epub+zip", "application/zip", DOCX, "text/plain", "text/markdown"],
    "application/vnd.google-apps.spreadsheet": ["application/x-vnd.oasis.opendocument.spreadsheet", "text/tab-separated-values", "application/pdf", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "text/csv", "application/zip", "application/vnd.oasis.opendocument.spreadsheet"],
    "application/vnd.google-apps.presentation": ["application/vnd.oasis.opendocument.presentation", "application/pdf", "application/vnd.openxmlformats-officedocument.presentationml.presentation", "text/plain"],
    "application/vnd.google-apps.drawing": ["application/pdf", "image/jpeg", "image/png", "image/svg+xml"],
}


def log(entry):
    with LOCK, open(f"{HERE}/requests.log", "a") as requests:
        requests.write(json.dumps(entry) + "\n")


class Drive(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def reply(self, status, body, content_type="application/json"):
        if isinstance(body, (dict, list)):
            body = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def error(self, status, reason, message):
        self.reply(status, {"error": {"code": status, "message": message, "errors": [{"reason": reason, "message": message}]}})

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        self.rfile.read(length)
        log({"method": "POST", "host": self.headers.get("Host"), "path": self.path})
        self.error(400, "badRequest", "not faked")

    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        query = dict(urllib.parse.parse_qsl(url.query))
        log({"method": "GET", "host": self.headers.get("Host"), "path": url.path, "query": query, "range": self.headers.get("Range")})
        if url.path == "/drive/v3/about":
            return self.reply(200, {"storageQuota": {"limit": "15000000000", "usage": "2500000", "usageInDrive": "2000000", "usageInDriveTrash": "1000"}, "exportFormats": EXPORT_FORMATS, "importFormats": {}})
        if url.path == "/drive/v3/files":
            return self.files_list(query)
        found = re.fullmatch(r"/drive/v3/files/([^/]+)", url.path)
        if found:
            file_id = "ROOT0" if found.group(1) == "root" else found.group(1)
            if file_id not in FILES:
                return self.error(404, "notFound", f"File not found: {file_id}.")
            if query.get("alt") == "media":
                return self.media(file_id)
            return self.reply(200, FILES[file_id])
        found = re.fullmatch(r"/fake-export/([^/]+)", url.path)
        if found and found.group(1) == "gDoc1" and query.get("as") == "docx":
            return self.reply(200, b"PK\x03\x04 fake docx of Plan", DOCX)
        if found and found.group(1) == "gDoc1" and query.get("as") == "pdf":
            return self.reply(200, b"%PDF-1.4 fake pdf of Plan\n%%EOF\n", "application/pdf")
        if found:
            return self.error(403, "exportSizeLimitExceeded", "This file is too large to be exported.")
        self.error(404, "notFound", "not faked")

    def files_list(self, query):
        q = query.get("q", "")
        parents = re.findall(r"'([A-Za-z0-9_-]+)' in parents", q)
        if parents and "fullText" not in q and "name contains" not in q:
            wanted = {"ROOT0" if parent == "root" else parent for parent in parents}
            return self.reply(200, {"files": [file for file in FILES.values() if set(file.get("parents", [])) & wanted]})
        # A search: page after page, to see whether rclone stops.
        page = int(query.get("pageToken") or 0)
        body = {"files": [dict(FILES["dupA"], id=f"hit{page}x{index}", name=f"hit {page}-{index}.txt") for index in range(2)]}
        if page + 1 < SEARCH_PAGES:
            body["nextPageToken"] = str(page + 1)
        return self.reply(200, body)

    def media(self, file_id):
        if file_id != "bigF":
            return self.reply(200, content(file_id), FILES[file_id]["mimeType"])
        start = 0
        ranged = self.headers.get("Range")
        if ranged:
            start = int(re.fullmatch(r"bytes=(\d+)-(\d*)", ranged).group(1))
        self.send_response(206 if ranged else 200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(BIG - start))
        self.end_headers()
        delay_file = f"{HERE}/big-delay"
        delay = float(open(delay_file).read().strip()) if os.path.exists(delay_file) else 0.0
        position = start
        try:
            while position < BIG:
                length = min(MIB - position % MIB, BIG - position)
                self.wfile.write(big_chunk(position, length))
                position += length
                if delay:
                    time.sleep(delay)
        except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
            log({"event": "client stopped big download", "at": position})


class Proxy(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    context = None

    def log_message(self, *args):
        pass

    def do_CONNECT(self):
        log({"method": "CONNECT", "target": self.path})
        self.send_response(200, "Connection Established")
        self.end_headers()
        self.wfile.flush()
        Drive(self.context.wrap_socket(self.connection, server_side=True), self.client_address, self.server)
        self.close_connection = True


class Server(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


def main():
    if len(sys.argv) > 3 and sys.argv[3] == "digest":
        print(big_digest())
        return
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(f"{HERE}/leaf.pem", f"{HERE}/leaf.key")
    context.set_alpn_protocols(["http/1.1"])
    Proxy.context = context
    FILES["bigF"]["md5Checksum"] = open(f"{HERE}/big.md5").read().strip()
    Server(("127.0.0.1", PORT), Proxy).serve_forever()


if __name__ == "__main__":
    main()
