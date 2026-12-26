"""Fetch only the seven Neutral captures from the 100STYLE archive."""
from pathlib import Path
import struct
import time
import subprocess
import zlib

URL = "https://zenodo.org/records/8127870/files/100STYLE.zip?download=1"
# Local header offset, DEFLATE length and CRC32 from this release's ZIP directory.
MEMBERS = {
    "ID": (729978743, 599028, 104274747),
    "FW": (737218124, 2388115, 1851776221),
    "FR": (733890804, 1447344, 500800280),
    "BW": (727345608, 2632771, 1066606931),
    "BR": (725481442, 1863802, 638740746),
    "SW": (735338512, 1879248, 4162518254),
    "SR": (732783375, 1107065, 3306538918),
}


def fetch(folder, key, offset, size, checksum):
    path = folder / f"Neutral_{key}.bvh"
    if path.is_file() and zlib.crc32(path.read_bytes()) == checksum:
        return
    for attempt in range(5):
        try:
            block = subprocess.check_output([
                'curl', '-fsSL', '--max-time', '60', '--max-filesize', str(size + 256),
                '--range', f'{offset}-{offset + size + 255}', URL
            ])
            n, extra = struct.unpack_from("<HH", block, 26)
            if block[:4] != b"PK\x03\x04" or block[30:30+n] != f"100STYLE/Neutral/{path.name}".encode():
                raise OSError("Unexpected ZIP entry")
            start = 30 + n + extra
            data = zlib.decompress(block[start:start + size], -15)
            if zlib.crc32(data) != checksum:
                raise OSError("Checksum mismatch")
            path.write_bytes(data)
            print(path.name, len(data), flush=True)
            return
        except (OSError, zlib.error, struct.error, subprocess.CalledProcessError):
            if attempt == 4:
                raise
            time.sleep(2 ** attempt)


if __name__ == "__main__":
    cache = Path(__file__).resolve().parents[2] / "target" / "motion"
    cache.mkdir(parents=True, exist_ok=True)
    for code, entry in MEMBERS.items():
        fetch(cache, code, *entry)
