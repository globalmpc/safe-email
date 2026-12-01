"""Extract one structured invoice inside the offline guest."""
import re
import resource
import subprocess
import sys
from email import policy
from email.parser import BytesParser
from pathlib import Path
from tempfile import TemporaryDirectory

MAX_MESSAGE = 8 * 1024 * 1024
MAX_TEXT = 256 * 1024
MAX_DEPTH = 8
MAX_PARTS = 32
ARCHIVE_SIGNATURES = (b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08", b"7z\xbc\xaf\x27\x1c", b"Rar!", b"\x1f\x8b")


class Hold(Exception):
    pass


def pdf_text(data):
    with TemporaryDirectory() as temp:
        source = Path(temp, "document.pdf")
        result = Path(temp, "output")
        source.write_bytes(data)
        with result.open("wb") as output:
            subprocess.run(
                ["pdfinfo", str(source)], stdout=output, stderr=subprocess.DEVNULL,
                check=True, timeout=5,
            )
        info = result.read_text(encoding="utf-8")
        if not re.search(r"^Encrypted:\s+no\s*$", info, re.MULTILINE):
            raise Hold("encrypted_pdf")
        pages = re.search(r"^Pages:\s+([0-9]+)\s*$", info, re.MULTILINE)
        if not pages or not 1 <= int(pages[1]) <= 10:
            raise Hold("resource_limit")
        subprocess.run(
            ["pdftotext", "-enc", "UTF-8", str(source), str(result)],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True, timeout=5,
        )
        if result.stat().st_size > MAX_TEXT:
            raise Hold("resource_limit")
        return result.read_text(encoding="utf-8")


def candidate(text):
    fields = re.findall(r"^[ \t]*(Supplier|Currency|Amount):[ \t]*([^\r\n]*)", text, re.MULTILINE)
    if not fields:
        return None
    values = {name: value.strip() for name, value in fields}
    if len(fields) != len(values):
        raise Hold("conflicting_fields")
    if len(values) != 3:
        raise Hold("missing_fields")
    supplier, currency, amount = (values[key] for key in ("Supplier", "Currency", "Amount"))
    if supplier not in ("V01", "V02"):
        raise Hold("invalid_fields")
    if currency == "USD" and re.fullmatch(r"[0-9]{1,18}\.[0-9]{2}", amount):
        minor = int(amount.replace(".", ""))
    elif currency == "KRW" and re.fullmatch(r"[0-9]{1,20}", amount):
        minor = int(amount)
    else:
        raise Hold("invalid_fields")
    if minor >= 2**64:
        raise Hold("invalid_fields")
    return f"v1|{supplier}|{currency}|{minor}"


def extract(data):
    if not data or len(data) > MAX_MESSAGE:
        raise Hold("resource_limit")
    root = BytesParser(policy=policy.default).parsebytes(data)
    pending = [(root, 0)]
    results = set()
    parts = 0
    while pending:
        part, depth = pending.pop()
        parts += 1
        if depth > MAX_DEPTH or parts > MAX_PARTS:
            raise Hold("resource_limit")
        if part.defects:
            raise Hold("malformed_mime")
        kind = part.get_content_type()
        if kind in ("multipart/mixed", "multipart/alternative", "multipart/related") and part.is_multipart():
            pending.extend((child, depth + 1) for child in part.iter_parts())
            continue
        if kind not in ("text/plain", "text/html", "application/pdf"):
            raise Hold("unsupported_part")
        encoding = str(part.get("Content-Transfer-Encoding", "7bit")).lower().strip()
        if encoding not in ("7bit", "8bit", "binary", "base64", "quoted-printable"):
            raise Hold("unsupported_part")
        payload = part.get_payload(decode=True)
        if part.defects or payload is None:
            raise Hold("malformed_mime")
        if payload.startswith(ARCHIVE_SIGNATURES):
            raise Hold("unsupported_part")
        if kind == "text/html":
            if part.get_content_disposition() == "attachment" or part.get_filename():
                raise Hold("unsupported_part")
            continue
        if kind == "application/pdf":
            if not payload.startswith(b"%PDF-"):
                raise Hold("unsupported_part")
            text = pdf_text(payload)
        else:
            if len(payload) > MAX_TEXT:
                raise Hold("resource_limit")
            charset = (part.get_content_charset() or "ascii").lower()
            if charset not in ("ascii", "us-ascii", "utf-8", "iso-8859-1", "windows-1252"):
                raise Hold("unsupported_part")
            text = payload.decode(charset)
        frame = candidate(text)
        if frame:
            results.add(frame)
        if len(results) > 1:
            raise Hold("conflicting_fields")
    if not results:
        raise Hold("missing_fields")
    return results.pop()


def main():
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    resource.setrlimit(resource.RLIMIT_FSIZE, (MAX_MESSAGE, MAX_MESSAGE))
    resource.setrlimit(resource.RLIMIT_AS, (256 * 1024 * 1024,) * 2)
    resource.setrlimit(resource.RLIMIT_CPU, (15, 15))
    try:
        size = int.from_bytes(sys.stdin.buffer.read(4), "big")
        if not 0 < size <= MAX_MESSAGE:
            raise Hold("resource_limit")
        data = sys.stdin.buffer.read(size)
        if len(data) != size:
            raise Hold("malformed_mime")
        result = extract(data)
    except Hold as error:
        result = f"QUARANTINE {error}"
    except (OSError, ValueError, RecursionError, subprocess.SubprocessError):
        result = "QUARANTINE extraction_failed"
    sys.stdout.write(result)
    sys.stdout.flush()


if __name__ == "__main__":
    main()
