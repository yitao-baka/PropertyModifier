from pathlib import Path
import zipfile
from PIL import Image, ImageDraw

root = Path(__file__).resolve().parents[1]
out = root / 'tests' / 'fixtures'
out.mkdir(parents=True, exist_ok=True)

CORE = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<dc:title>Fixture title</dc:title><dc:creator>Fixture author</dc:creator><cp:lastModifiedBy>Fixture editor</cp:lastModifiedBy>
</cp:coreProperties>'''
APP = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><Company>Fixture Company</Company><Manager>Fixture Manager</Manager></Properties>'''
CT = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>'''
RELS = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/></Relationships>'''
DOC = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body/></w:document>'''
XLS = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>'''
PPT = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"/>'''

def make_ooxml(path, main_name, main_data):
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as z:
        z.writestr('[Content_Types].xml', CT)
        z.writestr('_rels/.rels', RELS)
        z.writestr(main_name, main_data)
        z.writestr('docProps/core.xml', CORE)
        z.writestr('docProps/app.xml', APP)

make_ooxml(out / 'sample.docx', 'word/document.xml', DOC)
make_ooxml(out / 'sample.xlsx', 'xl/workbook.xml', XLS)
make_ooxml(out / 'sample.pptx', 'ppt/presentation.xml', PPT)

META = '''<?xml version="1.0" encoding="UTF-8"?>
<office:document-meta xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/"><office:meta><meta:generator>Fixture Generator</meta:generator><dc:title>ODF Fixture</dc:title><dc:creator>ODF Author</dc:creator><dc:description>ODF Description</dc:description><meta:keyword>one</meta:keyword><meta:keyword>two</meta:keyword><meta:creation-date>2026-11-01T10:00:00+08:00</meta:creation-date><dc:date>2026-11-02T11:00:00+08:00</dc:date><meta:user-defined meta:name="Project">Fixture</meta:user-defined></office:meta></office:document-meta>'''
MANIFEST = '''<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/><manifest:file-entry manifest:full-path="meta.xml" manifest:media-type="text/xml"/></manifest:manifest>'''
with zipfile.ZipFile(out / 'sample.odt', 'w') as z:
    z.writestr('mimetype', 'application/vnd.oasis.opendocument.text', compress_type=zipfile.ZIP_STORED)
    z.writestr('META-INF/manifest.xml', MANIFEST)
    z.writestr('meta.xml', META)
    z.writestr('content.xml', '<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"/>')

# Minimal valid one-page PDF with an Info dictionary.
xmp = '''<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:pdf="http://ns.adobe.com/pdf/1.3/" xmlns:xmp="http://ns.adobe.com/xap/1.0/">
<dc:title><rdf:Alt><rdf:li xml:lang="x-default">PDF Fixture</rdf:li></rdf:Alt></dc:title>
<dc:creator><rdf:Seq><rdf:li>PDF Author</rdf:li></rdf:Seq></dc:creator>
<dc:subject><rdf:Bag><rdf:li>PDF Subject</rdf:li></rdf:Bag></dc:subject>
<pdf:Keywords>pdf, fixture</pdf:Keywords>
<xmp:CreatorTool>Fixture Creator</xmp:CreatorTool>
<pdf:Producer>Fixture Producer</pdf:Producer>
<xmp:CreateDate>2026-11-01T10:00:00+08:00</xmp:CreateDate>
<xmp:ModifyDate>2026-11-02T11:00:00+08:00</xmp:ModifyDate>
</rdf:Description>
</rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>'''.encode("utf-8")

objects = []
objects.append(b"<< /Type /Catalog /Pages 2 0 R /Metadata 6 0 R >>")
objects.append(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
objects.append(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Contents 4 0 R >>")
stream = b"BT /F1 12 Tf 72 720 Td (Hello PropertyModifier) Tj ET"
objects.append(b"<< /Length " + str(len(stream)).encode() + b" >>\nstream\n" + stream + b"\nendstream")
objects.append(b"<< /Title (PDF Fixture) /Author (PDF Author) /Subject (PDF Subject) /Keywords (pdf, fixture) /Creator (Fixture Creator) /Producer (Fixture Producer) /CreationDate (D:20261101100000+08\'00\') /ModDate (D:20261102110000+08\'00\') >>")
objects.append(b"<< /Type /Metadata /Subtype /XML /Length " + str(len(xmp)).encode() + b" >>\nstream\n" + xmp + b"\nendstream")
buf = bytearray(b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n")
offsets = [0]
for i, obj in enumerate(objects, start=1):
    offsets.append(len(buf))
    buf += f"{i} 0 obj\n".encode() + obj + b"\nendobj\n"
xref = len(buf)
buf += f"xref\n0 {len(objects)+1}\n".encode()
buf += b"0000000000 65535 f \n"
for offset in offsets[1:]:
    buf += f"{offset:010d} 00000 n \n".encode()
buf += f"trailer\n<< /Size {len(objects)+1} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
(out / "sample.pdf").write_bytes(bytes(buf))
# Blank image fixture with a soft gradient.
img = Image.new('RGB', (640, 360), '#e8f2ff')
draw = ImageDraw.Draw(img)
for y in range(360):
    draw.line((0, y, 640, y), fill=(232 - y//8, 242 - y//12, 255 - y//20))
img.save(out / 'sample.jpg', quality=90)
img.save(out / 'sample.png')
img.save(out / 'sample.webp', 'WEBP', quality=90)

print('fixtures generated:', ', '.join(p.name for p in sorted(out.iterdir())))
