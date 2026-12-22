"""Makes the files of fixtures/: the catalogue of a small museum as CSV and as
Excel, a finding aid, and a folder of photographs. Everything in them is
invented. Values holding "CANARI" must never reach a public page.

    pip install pillow openpyxl && python3 make-fixtures.py
"""

import csv
import io
import pathlib
import random

from openpyxl import Workbook
from PIL import Image, ImageDraw

HERE = pathlib.Path(__file__).parent / "fixtures"
random.seed(7)

THINGS = [
    ("Vase", "Atelier Marchand", "vers 1890", "faïence", "H. 32 cm ; D. 14 cm", "Vase à décor d’iris bleus."),
    ("Coffre", "", "XVIIIe siècle", "chêne, fer", "H. 58 cm ; L. 102 cm", "Coffre de mariage à ferrures."),
    ("Affiche", "Jeanne Lormeau", "1925", "papier, lithographie", "H. 120 cm ; L. 80 cm", "Affiche pour la foire de printemps."),
    ("Sabot", "", "1880-1900", "hêtre", "L. 27 cm", "Paire de sabots d’enfant."),
    ("Barque", "Yves Kerdreux", "1931", "bois, toile", "L. 48 cm", "Maquette de barque de pêche."),
    ("Horloge", "Paul Delmas", "1842", "noyer, laiton", "H. 230 cm", "Horloge comtoise, cadran émaillé."),
    ("Herbier", "Marie Aubert", "1867", "papier, plantes", "H. 40 cm ; L. 28 cm", "Herbier de 120 planches."),
    ("Coiffe", "", "début du XXe siècle", "coton, dentelle", "H. 18 cm", "Coiffe de fête."),
]


def museum():
    head = [
        "N° inventaire", "Désignation", "Auteur", "Datation", "Matière", "Dimensions",
        "Description", "Collection", "Mode d'acquisition", "Ancien propriétaire",
        "Valeur d'assurance", "Emplacement réserve", "Obs. EV",
    ]
    rows = []
    for n in range(1, 25):
        thing, maker, date, matter, size, text = THINGS[(n - 1) % len(THINGS)]
        rows.append([
            f"2019.{n}.1", thing, maker, date, matter, size, text,
            random.choice(["Arts décoratifs", "Vie quotidienne"]),
            random.choice(["don", "achat"]), f"CANARI Proprio {n}", f"{n * 100} CANARI-EUR",
            f"CANARI-R{n}-E3", f"CANARI remarque {n}",
        ])
    return head, rows


def make_csv():
    head, rows = museum()
    out = io.StringIO()
    writer = csv.writer(out, delimiter=";", lineterminator="\r\n")
    writer.writerow(head)
    writer.writerows(rows)
    # As a French Excel writes it.
    (HERE / "objets du musée.csv").write_bytes(out.getvalue().encode("cp1252"))


def make_xlsx():
    book = Workbook()
    sheet = book.active
    sheet.title = "Objects"
    sheet.append(["Accession number", "Object name", "Title", "Artist", "Date made", "Materials",
                  "Description", "Location", "Insurance value", "Web"])
    english = [
        ("Teapot", "Teapot with swans", "Ada Fairlie", "c. 1785", "stoneware"),
        ("Painting", "The mill at dusk", "John Corrie", "1851", "oil on canvas"),
        ("Quilt", "Wedding quilt", "", "1860s", "cotton"),
        ("Sextant", "Sextant from the Maria", "Troth & Co", "1822", "brass, glass"),
        ("Mask", "Festival mask", "", "early 20th century", "wood, pigment"),
    ]
    for n in range(1, 31):
        name, title, artist, date, matter = english[(n - 1) % len(english)]
        public = "no" if n % 10 == 0 else "yes"
        hidden = " CANARI-HIDDEN" if public == "no" else ""
        sheet.append([f"1987.{n}", name, title + hidden, artist, date, matter,
                      f"{title}, in good condition.", f"CANARI-STORE-{n}", f"CANARI-{n * 250} GBP", public])
    for name, width in zip("ABCDEFG", (18, 16, 26, 18, 18, 18, 40)):
        sheet.column_dimensions[name].width = width
    book.save(HERE / "museum objects.xlsx")


def make_ead():
    parts = []
    series = [("Délibérations", "1801/1850"), ("Travaux publics", "1850/1914"), ("Écoles", "1833/1940")]
    for s, (title, dates) in enumerate(series, 1):
        files = "".join(f"""
        <c level="file" id="f{s}{n}"{' audience="internal"' if n == 4 else ''}>
          <did><unitid>12 Fi {s}/{n}</unitid><unittitle>{title}, dossier {n}{' CANARI-INTERNE' if n == 4 else ''}</unittitle>
            <unitdate normal="{1800 + 10 * s + n}">{1800 + 10 * s + n}</unitdate>
            <physdesc><extent>{n + 2} pièces</extent></physdesc>
            <physloc audience="internal">CANARI-MAGASIN-{s}{n}</physloc></did>
          <scopecontent><p>Plans, lettres et procès-verbaux du dossier {n}.</p></scopecontent>
        </c>""" for n in range(1, 6))
        parts.append(f"""
      <c level="series" id="s{s}">
        <did><unitid>12 Fi {s}</unitid><unittitle>{title}</unittitle><unitdate normal="{dates}">{dates.replace('/', '-')}</unitdate></did>{files}
      </c>""")
    (HERE / "fonds-12Fi.xml").write_text(f"""<?xml version="1.0" encoding="UTF-8"?>
<ead xmlns="urn:isbn:1-931666-22-9">
  <eadheader><eadid countrycode="FR">FRAD099_12Fi</eadid><filedesc><titlestmt><titleproper>Fonds de la commune de Saint-Aubert</titleproper></titlestmt></filedesc></eadheader>
  <archdesc level="fonds">
    <did><unitid>12 Fi</unitid><unittitle>Commune de Saint-Aubert</unittitle><unitdate normal="1801/1940">1801-1940</unitdate>
      <origination><corpname>Commune de Saint-Aubert</corpname></origination>
      <repository><corpname>Archives de Saint-Aubert</corpname></repository></did>
    <bioghist><p>La commune est créée en 1790.</p></bioghist>
    <dsc>{''.join(parts)}
    </dsc>
  </archdesc>
</ead>
""", encoding="utf-8")


XMP = """<?xpacket begin="\ufeff" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/" xmlns:Iptc4xmpExt="http://iptc.org/std/Iptc4xmpExt/2008-02-29/">
<dc:title><rdf:Alt><rdf:li xml:lang="x-default">{title}</rdf:li></rdf:Alt></dc:title>
<dc:description><rdf:Alt><rdf:li xml:lang="x-default">{text}</rdf:li></rdf:Alt></dc:description>
<dc:creator><rdf:Seq><rdf:li>Lise Tanguy</rdf:li></rdf:Seq></dc:creator>
<dc:rights><rdf:Alt><rdf:li xml:lang="x-default">© Lise Tanguy</rdf:li></rdf:Alt></dc:rights>
<dc:subject><rdf:Bag><rdf:li>port</rdf:li><rdf:li>mer</rdf:li></rdf:Bag></dc:subject>
<photoshop:DateCreated>{date}</photoshop:DateCreated><photoshop:City>Douarnenez</photoshop:City>
<Iptc4xmpExt:PersonInImage><rdf:Bag><rdf:li>CANARI Personne {n}</rdf:li></rdf:Bag></Iptc4xmpExt:PersonInImage>
</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"""


def make_photos():
    folder = HERE / "photographies"
    folder.mkdir(parents=True, exist_ok=True)
    names = ["Le port au matin", "Marché aux poissons", "Phare de la pointe", "Régate d’août",
             "Filets à sécher", "Quai sous la pluie"]
    for n, title in enumerate(names, 1):
        picture = Image.new("RGB", (900, 600), (140 + n * 12, 180, 230 - n * 10))
        draw = ImageDraw.Draw(picture)
        draw.rectangle((0, 380, 900, 600), fill=(30, 70 + n * 12, 110))
        draw.polygon([(120 * n, 390), (120 * n + 90, 170), (120 * n + 180, 390)], fill=(240, 235, 220))
        draw.ellipse((700, 60, 790, 150), fill=(250, 225, 150))
        exif = Image.Exif()
        # Where it was taken: a photographer's home, perhaps.
        exif.get_ifd(0x8825).update({1: "N", 2: (48.0, 5.0, 30.0), 3: "W", 4: (4.0, 19.0, 41.0)})
        exif[0x9003] = f"2021:0{n}:12 08:30:00"
        xmp = XMP.format(title=title, text=f"{title}, vu depuis la digue.", date=f"2021-0{n}-12", n=n)
        picture.save(folder / f"IMG_{n:04}.jpg", quality=70, exif=exif, xmp=xmp.encode())


if __name__ == "__main__":
    HERE.mkdir(exist_ok=True)
    make_csv()
    make_xlsx()
    make_ead()
    make_photos()
