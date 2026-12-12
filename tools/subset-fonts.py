"""Rebuild the UI fonts with fontTools from Google Fonts' Noto Sans SC/JP/KR.

Download each ofl/notosans{sc,jp,kr}/NotoSans{SC,JP,KR}[wght].ttf
from https://github.com/google/fonts into target/ as NotoSans{SC,JP,KR}.ttf.
"""

import json
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "crates/tockpaste-app"

for language, region in [("zh-cn", "SC"), ("ja", "JP"), ("ko", "KR")]:
    catalog = json.loads((APP / f"locales/{language}.json").read_text(encoding="utf-8"))
    text = catalog["name"] + "".join(catalog["messages"].values())
    font = TTFont(ROOT / f"target/NotoSans{region}.ttf")
    options = subset.Options()
    options.layout_features = []
    options.hinting = False
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes={ord(c) for c in text if ord(c) >= 0x3000})
    subsetter.subset(font)
    instantiateVariableFont(font, {"wght": 400}, inplace=True)
    font.save(APP / f"assets/NotoSans{region}-subset.ttf")
