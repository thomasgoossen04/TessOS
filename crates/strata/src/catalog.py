# Prints Strata's model list for this computer as one line of JSON. Run by tess-strata with the
# Python that Strata ships, since Strata has no command that lists what it offers.
import json
import sys

sys.path.insert(0, sys.argv[1])
from strata_cli.launch.catalog import Catalog

catalog = Catalog()
hardware = catalog.hardware()
models = [
    {
        "family": row.family,
        "title": row.family_title,
        "model": row.model,
        "name": catalog.model_name_of(row.family, row.model),
        "about": row.about,
        "download_gb": row.download_gb,
        "ram_gb": row.need_ram_gb,
        "words": row.words,
        "recommended": row.recommended,
    }
    for row in catalog.rows(hardware)
    if row.offered and not row.custom
]
gpu = any(card.get("usable") for card in hardware.get("gpus") or [])
print(json.dumps({"gpu": gpu, "models": models}))
