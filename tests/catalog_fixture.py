"""Entirely synthetic directory used by the two native window tours."""
import math

# Title, author, voice, jacket, progress. Page one covers multiple display rows.
BOOKS = [
    ("森林来信", "林舟", "闻溪", 0, 0),
    ("鲸鱼的夏天", "秦明月", "林初", 4, 36),
    ("越过沙丘以后", "罗青", "顾清野", 1, 0),
    ("风吹过松林", "林舟", "苏晴", 5, 68),
    ("来自夜空的第七封信", "秦明月", "闻溪", 2, 0),
    ("北岸灯塔", "江风", "林初", 3, 0),
    ("潮汐档案", "林舟", "陆星", 6, 0),
    ("咖啡馆的最后一盏灯", "苏染", "齐晚", 7, 100),
    ("白桦林的冬日", "陈北", "何岸", 8, 43),
    ("岛屿的回声", "南风", "晚星", 9, 0),
    ("山谷手记", "许晴川", "江远", None, 0),
    ("远行者的地图", "方洲", "陆星", 10, 0),
    ("雨落在屋檐上", "陈北", "齐晚", 11, 100),
    ("河流的起点", "江风", "晚星", 12, 0),
    ("写给海岸的信", "林舟", "苏晴", 13, 0),
    ("松鼠邮局", "林遥", "齐晚", 4, 0),
    ("星球漫游手册", "许晴川", "晚星", 2, 0),
    ("风的来处", "夏岚", "江远", 1, 0),
    ("古城小巷", "方洲", "何岸", 7, 0),
    ("北国之秋", "陈北", "闻溪", 10, 0),
    ("半岛来信", "罗青", "顾清野", 3, 0),
    ("沿途的蓝", "秦明月", "苏晴", 12, 0),
    ("光影往事", "许晴川", "陆星", None, 0),
    ("春分的声音", "罗青", "晚星", 5, 0),
    ("雪夜旅人", "夏岚", "何岸", 8, 0),
    ("古镇风物志", "方洲", "齐晚", None, 0),
    ("海上的信号", "南风", "江远", 13, 0),
    ("拾光集", "苏染", "齐晚", 6, 0),
    ("风中的山", "苏染", "何岸", 10, 0),
    ("漫长的夜晚直到天亮", "江风", "顾清野", None, 0),
]
NAMES = {
    "authors": ["林舟", "林遥", "林清野", "林间的风", "林南音", "林时雨"],
    "narrators": ["林初", "林枫", "小林读书", "林清野", "林原"],
}


def identity(number):
    return f"20000000-0000-4000-8000-{number:012d}"


def page(items, request, cursor):
    assert request.get("cursor") in (None, [cursor])
    index = int("cursor" in request)
    return {"items": items[index*24:(index+1)*24], "current_page": index+1, "total_pages": (len(items)+23)//24,
            "next_cursor": cursor if len(items) > 24 and not index else None}


def respond(h, path, query, first, avatar, media, cursor):
    assert h.command == "GET" and query["limit"] == ["24"] and query["include_total"] == ["true"]
    keyword = query.get("q", [""])[0]
    if path == "discovery/entities":
        assert query["availability"] == ["available"]
        kind = query["kind"][0]
        rows = []
        for i, name in enumerate(NAMES[kind]):
            if keyword not in name:
                continue
            person = {"entity_id": identity(100+i), "name": name, "item_count": [4, 1, 6, 15, 8, 3][i]}
            if i == 3:
                person["avatar"] = {"avatar_id": avatar, "url": None}
            rows.append(person)
        return h.reply(200, page(rows, query, cursor))
    assert path == "items" and query["cards"] == query["has_audio"] == ["true"]
    if "sort" not in query:
        assert not keyword and query["availability"] == ["available"]
        assert query.get("listening") in (None, ["not_started"])
    order = query.get("sort",["title"])[0]
    assert order in ("title", "recent", "relevance")
    results = []
    authors = query.get("author_id")
    narrators = query.get("narrator_id")
    if authors or narrators:
        assert (authors or narrators) == [identity(100)] and query["availability"] == ["available"]
    for i, (name, author, narrator, art, at) in enumerate(BOOKS):
        if (authors and author != "林舟") or (narrators and narrator != "林初"):
            continue
        if any(not any(word in part for part in (name, author, narrator)) for word in keyword.split()):
            continue
        state = "completed" if at == 100 else "in_progress" if at else "not_started"
        if "listening" in query and query["listening"] != [state]:
            continue
        duration = 16000 if i == 0 else (6245+i*1477)*1000
        record = {"item_id": identity(i) if i else first, "title":name, "availability":"available",
                  "duration_ms":duration, "card":{"authors":[author], "narrators":[narrator], "has_audio":True,
                  "favorite": i in (1, 4, 8, 29), "progress_ms":duration*at//100 if at else None, "completed":at == 100}}
        if art is not None:
            record["cover"] = media.artwork(art) if art else media.COVER_INFO
        results.append(record)
    if order == "recent":
        results.reverse()
    if order == "relevance":
        results.sort(key=lambda row: keyword not in row["title"])
    return h.reply(200,page(results, query, cursor))


# Small procedural landscapes. No remote artwork or image dependencies.
def picture(index):
    palettes = [
        (0x0A718F, 0x9BDED0, 0xF9E4B9, 0x3D9CAE, 0x0C5269, 0x0C364C),
        (0xD9DFC2, 0xFBEACF, 0xED965F, 0x77A489, 0x336E63, 0x15464C),
        (0x5252A5, 0xECA1A9, 0xFFF4CC, 0x8D73B7, 0x373572, 0x1D2350),
        (0x944241, 0xEFAD69, 0xFFE7AE, 0xD16B46, 0x853635, 0x382039),
        (0x647FAA, 0xDEECF5, 0xFAF6DA, 0xD6E2E7, 0x96B1C5, 0x314962),
        (0x3EAAA4, 0xF4E8BD, 0xFDE2B1, 0x44A08B, 0x275969, 0x123646),
        (0x335679, 0xF7B976, 0xFFE4B7, 0x9C6D66, 0xB45442, 0x403350),
        (0x102C55, 0x4D8492, 0xEDF6F1, 0x46568C, 0x233553, 0x0A2B38),
        (0x2E6B86, 0xFFEECB, 0xFFE5BE, 0xC0C586, 0x508779, 0x20435A),
        (0xF49175, 0xFAD494, 0xFFF1D9, 0xEC8464, 0x386D7A, 0x244056),
    ]
    def rgb(value):
        return tuple(value >> k & 255 for k in (16, 8, 0))

    top, sky, sun, far, mid, near = map(rgb, palettes[index-4])
    center = 78 if index % 2 else 155
    radius = 30 + index%4*9
    pixels = []
    for y in range(300):
        t = min(1,y / 185)
        line = [tuple(round(a+(b-a)*t) for a,b in zip(top,sky))]*240
        for x in range(240):
            if (x-center)**2 + (y-105)**2 < radius**2:
                line[x] = sun
            if index in (6, 11) and (13*x+47*y+17*x*y)%793 < 2:
                line[x] = sun
        pixels.append(line)
    for x in range(240):
        for k, color in enumerate((far,mid,near)):
            h = 158+44*k + int(24*math.sin(x*.024+k*2+index)+13*math.cos(x*.04-index))
            for y in range(h,300):
                pixels[y][x] = color
        if index in (4,6,9,13):
            for y in range(190,300):
                pixels[y][x] = mid if y < 215 else near
                stripe = math.sin(.08*x+y*2.4)
                if y%7 < 2 and stripe > 0.04 and abs(x-center)<(y-174)*.36:
                    pixels[y][x] = sun
                elif y%13==0 and stripe > 0.2:
                    pixels[y][x] = far
        if index in (5,8,10,12):
            for pos in [6,27,45,75,165,197,228]:
                for y in range(126+pos%49,300):
                    d = y-(126+pos%49)
                    if abs(x-pos)<min(27,(d%29+d/2)/3):
                        pixels[y][x] = near
        if index in (7,11):
            b = x//37
            roof = 131+23*(b%3)+abs(x%37-18)
            for y in range(roof,300):
                pixels[y][x] = sun if (x%37//9)%2 and 10<y%30<24 and 10<y-roof<74 else near
    return pixels
