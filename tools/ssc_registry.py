"""List SSC platform candidates without unpacking firmware or calibration data."""
import json
from pathlib import Path
import sys
import tarfile

DEFAULT = Path(__file__).resolve().parents[2] / "tapas-mainline-project/staging/firmware/hexagonrpcd.tar"
ROOT = "hexagonrpcd/sensors/registry/"


def records(path):
    out = {}
    with tarfile.open(path) as archive:
        for entry in archive:
            if not entry.name.startswith(ROOT):
                continue
            key = entry.name[len(ROOT):]
            if "/" in key or not key.endswith(("_platform.config", "_platform.orient", ".gyro.config")):
                continue
            if not entry.isfile() or not 0 < entry.size <= 65536 or key in out:
                raise ValueError(f"invalid or duplicate record {key}")
            with archive.extractfile(entry) as record:
                out[key] = json.load(record)[key]
    return out


def axes(record):
    if not record:
        return "-"
    values = [record[k]["data"] for k in "xyz"]
    if any(len(v) != 2 or v[0] not in "+-" for v in values) or sorted(v[1] for v in values) != list("xyz"):
        raise ValueError("invalid SSC axis permutation")
    return ",".join(values)


def inventory(data):
    for key in sorted(data):
        if not key.endswith("_platform.config"):
            continue
        name = key.removesuffix("_platform.config")
        fields = data[key]
        if "bus_instance" not in fields:
            continue
        def number(field):
            return int(fields[field]["data"], 0)
        yield (name, number("bus_type"), number("bus_instance"),
               hex(number("slave_config")), number("dri_irq_num") if "dri_irq_num" in fields else "-",
               axes(data.get(name + "_platform.orient")), name + ".gyro.config" in data)


if __name__ == "__main__":
    rows = list(inventory(records(Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT)))
    if not rows:
        sys.exit("no SSC platform records")
    print("candidate bus_type instance slave_config irq orientation gyro_config")
    for row in rows:
        print(*row)
