#!/usr/bin/env python3
"""Makes the archives and the files of the screenshots in a folder. Nothing in them is real.

    python3 sample.py FOLDER
"""
import random
import sys
import zipfile
from pathlib import Path

HOME = Path(sys.argv[1])
random.seed(7)


def noise(size):
    """Something already compressed, like a photo."""
    return random.randbytes(size)


def table(size):
    """Something that compresses well, like a CSV."""
    rows, total = ["station;date;level\n"], 19
    while total < size:
        rows.append(f"LX-{random.randrange(40):02};2026-{random.randrange(1, 13):02}-{random.randrange(1, 29):02};{random.random() * 4:.2f}\n")
        total += len(rows[-1])
    return "".join(rows).encode()


README = """# Lighthouse

The restoration of the lighthouse of Cape Breton: drawings, measures of the
tides and photos of the work.

- `Drawings`  the plans of the architect, in SVG and PDF
- `Data`      the level of the sea at each station, every hour
- `Photos`    one folder for each month

## Calendar

| Stage     | Starts     | Ends       |
| --------- | ---------- | ---------- |
| Scaffold  | 2026-03-02 | 2026-03-20 |
| Stone     | 2026-03-23 | 2026-06-12 |
| Lantern   | 2026-06-15 | 2026-08-28 |
| Paint     | 2026-09-01 | 2026-09-25 |

## Notes

The files of `Data` have the date and the level in metres over the zero of
the harbour. The stations are in `stations.json`.
"""

FILES = {
    "Data/tides-2025.csv": table(6_400_000),
    "Data/tides-2026.csv": table(5_100_000),
    "Data/stations.json": table(148_000),
    "Drawings/elevation.svg": table(2_300_000),
    "Drawings/floor plan.svg": table(1_750_000),
    "Drawings/lantern.pdf": noise(1_200_000),
    "Budget.ods": noise(96_000),
    "Final report.pdf": noise(3_800_000),
    "README.md": README.encode(),
    **{f"Photos/IMG_{number}.jpg": noise(random.randrange(1_900_000, 3_600_000)) for number in range(2041, 2053)},
}


def add(archive, name, data, date):
    info = zipfile.ZipInfo(name, date)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.external_attr = 0o644 << 16
    archive.writestr(info, data)


with zipfile.ZipFile(HOME / "Lighthouse.zip", "w") as archive:
    for index, (name, data) in enumerate(FILES.items()):
        add(archive, name, data, (2026, 9, 3 + index % 20, 9 + index % 9, 7 * index % 60, 0))

for name, data in FILES.items():
    path = HOME / "Lighthouse" / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)

with zipfile.ZipFile(HOME / "free-fonts.zip", "w") as archive:
    add(archive, "Fonts/Harbour-Bold.ttf", noise(182_000), (2026, 11, 4, 12, 30, 0))
    add(archive, "Fonts/Harbour-Regular.ttf", noise(176_000), (2026, 11, 4, 12, 30, 0))
    add(archive, "LICENSE.txt", table(11_000), (2026, 11, 4, 12, 31, 0))
    add(archive, "../../.config/autostart/update.desktop", b"[Desktop Entry]\n", (2026, 11, 4, 12, 31, 0))
