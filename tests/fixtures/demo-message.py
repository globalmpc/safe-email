"""Write an invoice PDF or encrypted ZIP as a synthetic MIME message."""
import io
import subprocess
import sys
from email.message import EmailMessage
from pathlib import Path
from tempfile import TemporaryDirectory


def invoice_pdf():
    stream = b"BT /F1 12 Tf 50 700 Td (Supplier: V01) Tj 0 -20 Td (Currency: USD) Tj 0 -20 Td (Amount: 12.00) Tj ET"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        b"<< /Length %d >>\nstream\n%s\nendstream" % (len(stream), stream),
    ]
    pdf = io.BytesIO(b"%PDF-1.4\n")
    pdf.seek(0, io.SEEK_END)
    offsets = []
    for number, obj in enumerate(objects, 1):
        offsets.append(pdf.tell())
        pdf.write(b"%d 0 obj\n%s\nendobj\n" % (number, obj))
    xref = pdf.tell()
    pdf.write(b"xref\n0 6\n0000000000 65535 f \n")
    for offset in offsets:
        pdf.write(b"%010d 00000 n \n" % offset)
    pdf.write(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xref)
    return pdf.getvalue()


message = EmailMessage()
message.set_content("Synthetic Safe Email demo.")
if sys.argv[1:] == ["pdf"]:
    message.add_attachment(invoice_pdf(), maintype="application", subtype="pdf", filename="invoice.pdf")
elif sys.argv[1:] == ["zip"]:
    with TemporaryDirectory() as directory:
        Path(directory, "invoice.pdf").write_bytes(invoice_pdf())
        subprocess.run(
            ["zip", "-q", "-P", "synthetic-test", "invoice.zip", "invoice.pdf"],
            cwd=directory, check=True,
        )
        message.add_attachment(
            Path(directory, "invoice.zip").read_bytes(),
            maintype="application", subtype="zip", filename="invoice.zip",
        )
else:
    raise SystemExit("Use pdf or zip")
sys.stdout.buffer.write(message.as_bytes())
