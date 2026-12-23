#!/usr/bin/env python3
"""Builds assets/ether-cams.json, the cams in destroy mode's ether.

Audits existing feeds for live + embeddable status (preserving proven always-live
streams), searches YouTube for live streams across categories and perennial 24/7
webcam networks, verifies multi-district Caltrans HLS streams and TfL London
JamCams, geolocates them, and expands underrepresented global regions:

    python3 tools/ether-cams.py
"""
import concurrent.futures as cf
import json
import re
import time
import urllib.parse
import urllib.request
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / 'assets' / 'ether-cams.json'
UA = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36'
HEADERS = {'User-Agent': UA, 'Accept-Language': 'en-US,en;q=0.9', 'Cookie': 'CONSENT=YES+cb; SOCS=CAESEwgDEgk0ODE3Nzk3MjQaAmVuIAEaBgiA_LyaBg'}

CATEGORIES = {
    'wild': ['bear cam', 'brown bear live cam', 'wolf cam live', 'moose cam live', 'bison cam live', 'wildlife live cam', 'deer cam live', 'fox den live cam', 'forest live cam animals', 'polar bear cam'],
    'birds': ['eagle nest cam', 'bald eagle live cam', 'osprey cam live', 'owl cam live', 'bird feeder live cam', 'hummingbird cam live', 'falcon cam live', 'stork nest live cam', 'puffin cam live', 'heron nest cam', 'hawk nest cam'],
    'ocean': ['aquarium live cam', 'jellyfish cam live', 'shark cam live', 'coral reef live cam', 'underwater live cam', 'kelp forest cam', 'sea otter cam live', 'penguin cam live', 'sea lion cam live', 'manatee cam live', 'reef cam live'],
    'africa & zoos': ['africa waterhole live cam', 'africam live', 'elephant cam live', 'giraffe cam live', 'zoo live cam', 'panda cam live', 'lion cam live', 'gorilla cam live', 'namibia waterhole live', 'tiger cam live', 'red panda cam'],
    'pets & farms': ['kitten cam live', 'puppy cam live', 'cat rescue live cam', 'farm animals live cam', 'goat cam live', 'chicken coop live cam', 'beehive live cam', 'horse stable live cam', 'dog shelter live cam'],
    'cities': ['times square live cam', 'shibuya live camera', 'tokyo live camera', 'new york live cam', 'london live cam', 'paris live cam', 'venice live cam', 'amsterdam live cam', 'dublin live cam', 'prague live cam', 'rome live cam', 'las vegas live cam', 'hong kong live cam', 'seoul live cam', 'bangkok live cam', 'istanbul live cam', 'new orleans live cam', 'chicago live cam', 'san francisco live cam', 'sydney live cam', 'singapore live cam', 'osaka live camera', 'kyoto live camera', 'edinburgh live cam', 'barcelona live cam', 'jackson hole town square live', 'key west live cam', 'nashville live cam', 'abbey road crossing live', 'street live cam 4k'],
    'land & sea': ['beach live cam', 'hawaii live cam', 'volcano live cam', 'northern lights live cam', 'mountain live cam', 'waterfall live cam', 'niagara falls live cam', 'yellowstone live cam', 'ski resort live cam', 'lake live cam', 'iceland live cam', 'alps live cam', 'surf live cam', 'desert live cam'],
    'machines': ['airport live cam', 'train live cam', 'harbor live cam', 'port live cam ships', 'railway live cam', 'bridge live cam', 'canal live cam', 'panama canal live cam', 'rocket launch pad live cam', 'construction site live cam'],
    'space': ['nasa live', 'observatory live cam', 'meteor cam live', 'starbase live', 'spaceflight live'],
}
MORE = {
    'wild': ['elk cam live', 'grizzly cam', 'bear den cam', 'beaver cam live', 'badger cam live', 'squirrel cam live', 'wildlife pond cam', 'bat cam live', 'trail cam live', 'raccoon cam live'],
    'birds': ['barn owl cam', 'kestrel cam live', 'nest box camera live', 'bird bath cam live', 'swallow nest cam', 'albatross cam', 'vulture cam live', 'condor cam live', 'woodpecker cam live', 'flamingo cam live', 'loon cam live', 'great horned owl cam'],
    'ocean': ['aquarium webcam', 'fish cam live', 'octopus cam', 'seal cam live', 'walrus cam live', 'dolphin cam live', 'beluga cam live', 'sea turtle cam live', 'tide pool cam live', 'whale cam live', 'pier underwater cam'],
    'africa & zoos': ['zoo webcam live', 'rhino cam live', 'zebra cam live', 'hippo cam live', 'cheetah cam live', 'leopard cam live', 'chimpanzee cam live', 'kangaroo cam live', 'koala cam live', 'sloth cam live', 'capybara cam live', 'monkey cam live', 'african wildlife live cam'],
    'pets & farms': ['cat cam live', 'dog cam live', 'pig cam live', 'cow barn cam live', 'duck cam live', 'bunny cam live', 'hamster cam live', 'animal shelter live cam', 'donkey cam live', 'llama cam live', 'sheep cam live'],
    'cities': ['berlin live cam', 'munich live cam', 'vienna live cam', 'budapest live cam', 'krakow live cam', 'warsaw live cam', 'stockholm live cam', 'oslo live cam', 'copenhagen live cam', 'helsinki live cam', 'reykjavik live cam', 'lisbon live cam', 'madrid live cam', 'seville live cam', 'florence live cam', 'milan live cam', 'naples live cam', 'athens live cam', 'zurich live cam', 'brussels live cam', 'bruges live cam', 'montreal live cam', 'toronto live cam', 'vancouver live cam', 'quebec city live cam', 'boston live cam', 'washington dc live cam', 'philadelphia live cam', 'miami live cam', 'seattle live cam', 'los angeles live cam', 'san diego live cam', 'denver live cam', 'austin live cam', 'mexico city live cam', 'havana live cam', 'buenos aires live cam', 'sao paulo live cam', 'cape town live cam', 'dubai live cam', 'tel aviv live cam', 'mumbai live cam', 'kathmandu live cam', 'taipei live camera', 'manila live cam', 'bali live cam', 'melbourne live cam', 'auckland live cam', 'sapporo live camera', 'fukuoka live camera', 'yokohama live camera', 'akihabara live camera', 'shinjuku live camera', 'dotonbori live camera', 'busan live cam', 'hanoi live cam', 'ライブカメラ 交差点', 'ライブカメラ 駅前', 'webcam live stadt', 'webcam en direct ville', 'webcam in diretta piazza', 'cámara en vivo ciudad', 'câmera ao vivo cidade', 'kamera na żywo rynek', 'canlı kamera şehir', 'livecam stad'],
    'land & sea': ['mountain webcam live', 'glacier cam live', 'fjord live cam', 'lighthouse live cam', 'river live cam', 'snow live cam', 'geyser live cam', 'canyon live cam', 'caribbean live cam', 'maldives live cam', 'greek island live cam', 'swiss alps webcam live', 'dolomites live cam', 'patagonia live cam', 'norway live cam', 'scotland live cam', 'ireland live cam', 'cornwall live cam', 'lake tahoe live cam', 'grand canyon live cam', 'ライブカメラ 海', 'ライブカメラ 富士山'],
    'machines': ['airport webcam live', 'plane spotting live', 'railcam live', 'tram live cam', 'ferry live cam', 'ship cam live', 'lock live cam', 'drawbridge live cam', 'container port live cam', 'wind farm live cam', 'dam live cam', 'highway live cam'],
    'space': ['rocket launch live cam', 'spaceport live cam', 'all sky camera live', 'earth from space live nasa', 'iss live stream earth'],
}
# Perennial 24/7 webcam networks that maintain continuous long-running streams
PERENNIAL = {
    'wild': ['explore.org bears live', 'explore.org wildlife live', 'explore.org wolves live', 'explore.org live nature'],
    'birds': ['explore.org birds live', 'cornell lab bird cam live', 'explore.org eagle nest live', 'explore.org owl live'],
    'ocean': ['explore.org ocean live', 'monterey bay aquarium live cam', 'georgia aquarium live cam', 'aquarium of the pacific live cam'],
    'africa & zoos': ['explore.org africa live', 'africam live stream', 'san diego zoo live cam', 'smithsonian national zoo live cam', 'houston zoo live cam'],
    'pets & farms': ['explore.org puppy cam', 'explore.org kitten cam', 'explore.org farm sanctuary live'],
    'cities': ['earthcam live', 'skylinewebcams live', 'times square earthcam live', 'abbey road earthcam live', 'dublin earthcam live', 'bourbon street earthcam live', 'key west earthcam live', 'venice skylinewebcams live', 'rome skylinewebcams live', 'shibuya scramble crossing live 24/7', 'kabukicho shinjuku live camera 24/7'],
    'land & sea': ['earthcam beach live', 'skylinewebcams beach live', 'skylinewebcams mountain live', 'kilauea volcano usgs live', 'old faithful yellowstone live cam', 'mount fuji live camera 24/7', 'waikiki beach live cam 24/7', 'niagara falls live cam 24/7'],
    'machines': ['virtual railfan live', 'railstream live', 'lax airport live cam', 'heathrow airport live cam', 'haneda airport live camera', 'rotterdam port live cam', 'panama canal live cam'],
    'space': ['nasaspaceflight starbase live', 'labpadre starbase live', 'nasa iss live earth'],
}
for cat, qs in MORE.items():
    CATEGORIES[cat] = CATEGORIES[cat] + qs
for cat, qs in PERENNIAL.items():
    CATEGORIES[cat] = PERENNIAL[cat] + CATEGORIES[cat]

CITY_BAD = re.compile(r'news|clock|bedroom|render|asmr|watch party|radio|podcast|game|leafs|faceoff|church|\bmass\b|world|around the|tour\b|top live', re.I)
CITIES = {
    'montréal': (['montreal live cam', 'montréal webcam', 'caméra en direct montréal', 'old port montreal live cam', 'mont royal live cam', 'downtown montreal live cam', 'faucons udem', 'montreal trudeau airport live', 'aéroport montréal webcam'],
                 r'montr[eé]al|mont[- ]royal|jacques[- ]cartier|udem|trudeau', r'quebec city|québec city|port de québec'),
    'toronto': (['toronto live cam', 'toronto skyline live cam', 'cn tower live cam', 'torontolive4k', 'toronto railcam', 'gardiner expressway live', 'toronto harbourfront live cam', 'toronto island live cam'],
                r'toronto|cn tower|gardiner', r'buffalo'),
    'san francisco': (['san francisco live cam', 'golden gate bridge live cam', 'bay bridge live cam', 'pier 39 live cam', 'fishermans wharf live cam', 'alcatraz live cam', 'san francisco bay live cam'],
                      r'san francisco|golden gate|alcatraz|pier 39|fisherman.?s wharf|\bsfo\b|oakland bay bridge', r'tamsui|village|淡水|30a|mid-bay'),
    'belgium': (['belgium live webcam', 'belgique webcam direct', 'weercamera live', 'brugge live cam', 'oostende live cam', 'gent live cam', 'antwerpen live cam', 'brussels live cam', 'bruxelles webcam', 'knokke live cam'],
                r'belgi|brussel|bruxelles|\bbrugge\b|\bbruges\b|oostende|ostend|\bgent\b|ghent|antwerp|knokke|de panne|koksijde|nieuwpoort|zeebrugge|blankenberge|leuven|li[eè]ge|namur|weercamera', r'^$'),
}
SORT = [
    ('ocean', r'aquarium|reef|underwater|jelly|shark|penguin|otter|\bseals?\b|sea lion|manatee|whale|orca|kelp|coral|crab|\bfish'),
    ('birds', r'eagle|osprey|falcon|peregrine|\bowl|hawk|heron|stork|puffin|\bbird|\bnest\b|feeder|hummingbird|condor'),
    ('space', r'\biss\b|space station|starbase|launch (pad|complex|facility)|observatory|meteor'),
    ('machines', r'\brail|train|station|airport|port of|harbou?r|\bships?\b|cruise|bridge|canal|construction'),
    ('africa & zoos', r'africa|safari|waterhole|elephant|giraffe|\blions?\b|gorilla|orangutan|panda|\bzoo\b|namibia|kenya|tanzania|rhino|zebra'),
    ('pets & farms', r'kitten|puppy|\bcats?\b|\bdogs?\b|farm|goat|chicken|coop|sheep|horse|foal|alpaca|\bpigs?\b|beehive|rescue|sanctuary'),
    ('wild', r'katmai|brooks falls|anan bear|\bbears?\b|\bwol(f|ves)\b|bison|moose|\bdeer\b|\bfox|\belk\b|wildlife'),
    ('land & sea', r'beach|\blake\b|mountain|volcano|kilauea|waterfall|\bfalls\b|\bski\b|surf|aurora|northern lights'),
    ('cities', r'square|street|crossing|\bcity\b|downtown|\btown\b|plaza|avenue|\bpub\b|shibuya|times sq'),
]
SPACE_OK = re.compile(r'^NASA$|NASASpaceflight|Observatory|LabPadre|Avid Space|Virtual Telescope|Spaceflight Now|SpaceX|Astro\b|Meteor|Sen\b|USGS', re.I)
GOOD = re.compile(r'\bcam\b|cams\b|camera|webcam|kamera|c[aâá]mera|cam[eé]ra|canl[ıi]|\bnest\b|explore\.org|earthcam|skylinewebcams|virtual railfan|railstream|africam|live ?view|live ?stream|livestream|\b24/7\b|waterhole|aquarium|\bzoo\b|ライブ|カメラ', re.I)
BAD = re.compile(r'news|radio|music|lo-?fi|beats|relax|sleep|asmr|ambien|sounds?\b|fireplace|screensaver|piano|jazz|\bmix\b|game|gaming|minecraft|fortnite|roblox|\bgta\b|church|\bmass\b|prayer|sermon|trading|crypto|bitcoin|stock|podcast|reaction|election|\bwar\b|attack|missile|breaking|football|soccer|\bnba\b|\bnfl\b|\bmatch\b|ai generated|\bloop\b|simulat|4k video|drone footage|meditat|yoga|chat|\bq&a\b|pray|bible|quran|rosary|tv channel|tv live|\bfm\b|scanner|police|fire dept|emergency|traffic stop|shooting', re.I)
CHANNEL_BAD = re.compile(r'news|tv\b|radio|music|lofi|records', re.I)


def get(url, timeout=20, extra_headers=None):
    hdrs = dict(HEADERS)
    if extra_headers:
        hdrs.update(extra_headers)
    req = urllib.request.Request(url, headers=hdrs)
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read().decode('utf8', 'ignore')


def search(query):
    url = 'https://www.youtube.com/results?' + urllib.parse.urlencode({'search_query': query, 'sp': 'EgJAAQ=='})
    try:
        html = get(url)
    except Exception as e:
        print('  search failed:', query, e, flush=True)
        return []
    m = re.search(r'var ytInitialData = (\{.*?\});</script>', html)
    if not m:
        return []
    found = []

    def walk(o):
        if isinstance(o, dict):
            v = o.get('videoRenderer')
            if v and 'videoId' in v:
                title = ''.join(r.get('text', '') for r in v.get('title', {}).get('runs', []))
                owner = ''.join(r.get('text', '') for r in v.get('ownerText', {}).get('runs', []))
                live = 'LIVE' in json.dumps(v.get('badges', [])) + json.dumps(v.get('thumbnailOverlays', []))
                found.append({'id': v['videoId'], 'title': title, 'owner': owner, 'live': live})
            for x in o.values():
                walk(x)
        elif isinstance(o, list):
            for x in o:
                walk(x)
    walk(json.loads(m.group(1)))
    return found


def oembed_embeddable(vid):
    """Fast embeddability check via YouTube oEmbed (for streams freshly confirmed LIVE by search)."""
    try:
        url = f'https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={vid}&format=json'
        req = urllib.request.Request(url, headers={'User-Agent': UA})
        with urllib.request.urlopen(req, timeout=8) as r:
            return r.status == 200
    except Exception:
        return False


def verify_yt_live(vid):
    """Verify an existing catalogued YouTube video is CURRENTLY live, playable, and embeddable."""
    try:
        html = get(f'https://www.youtube.com/watch?v={vid}', 12)
        if '"playabilityStatus":{"status":"OK"' not in html:
            return False
        if '"playableInEmbed":true' not in html:
            return False
        if '"isLiveNow":true' in html:
            return True
        if '"isLive":true' in html and '"endTimestamp"' not in html:
            return True
        return False
    except Exception:
        return False


embeddable = oembed_embeddable


def verify_hls(url):
    """Verify an HLS .m3u8 endpoint responds HTTP 200 with a valid playlist and CORS."""
    try:
        req = urllib.request.Request(url, headers={**HEADERS, 'Origin': 'https://stephenfay.xyz'})
        with urllib.request.urlopen(req, timeout=7) as r:
            body = r.read(256).decode('utf8', 'ignore')
            acao = r.headers.get('Access-Control-Allow-Origin', '')
            return r.status == 200 and '#EXTM3U' in body and acao in ('*', 'https://stephenfay.xyz')
    except Exception:
        return False


def fetch_caltrans_district(num, max_cams=40, county_filter=None):
    """Fetch and verify live CORS-enabled Caltrans HLS cameras for a district."""
    url = f'https://cwwp2.dot.ca.gov/data/d{num}/cctv/cctvStatusD{num:02d}.json'
    try:
        data = json.loads(get(url, 15))['data']
    except Exception as e:
        print(f'  caltrans D{num:02d} failed:', e, flush=True)
        return []
    candidates = []
    for d in data:
        cc = d['cctv']
        loc, img = cc['location'], cc['imageData']
        if cc.get('inService') != 'true' or not img.get('streamingVideoURL'):
            continue
        county = loc.get('county', '')
        if county_filter and county not in county_filter:
            continue
        try:
            lat, lon = float(loc['latitude']), float(loc['longitude'])
        except Exception:
            continue
        name = loc['locationName'].split('--')[-1].strip()
        candidates.append((name, county, lat, lon, img['streamingVideoURL'], img.get('static', {}).get('currentImageURL', '')))
    step = max(1, len(candidates) // (max_cams * 3))
    sample = candidates[::step][:max_cams * 3]
    verified = []
    with cf.ThreadPoolExecutor(16) as ex:
        for item, ok in zip(sample, ex.map(lambda x: verify_hls(x[4]), sample)):
            if not ok:
                continue
            name, county, lat, lon, stream_url, poster = item
            place = f'{county}, California' if county else 'California'
            entry = {
                'k': 'hls', 'id': stream_url, 'n': short(name),
                't': f'{name}, {county}' if county else name,
                'by': f'Caltrans D{num:02d} live cam',
                'll': [round(lat, 3), round(lon, 3)], 'pl': place,
            }
            if poster:
                entry['poster'] = poster
            verified.append(entry)
            if len(verified) >= max_cams:
                break
    print(f'  caltrans D{num:02d}: {len(verified)} verified live HLS (sampled {len(sample)}/{len(candidates)})', flush=True)
    return verified


def clean(title, owner):
    t = re.sub(r'[\U0001F000-\U0001FFFF\u2600-\u27bf\ufe0f\u200d]', '', title)
    t = re.sub(r'【[^】]*】|\[[^\]]*\]|\([^)]*\b(live|4k|hd|24/7)\b[^)]*\)', ' ', t, flags=re.I)
    t = re.split(r'\s[|｜]\s|\s\|\s?|\s-\s(?=powered by|by\s)', t)[0]
    t = re.sub(r'\b(live\s*(stream(ing)?|cam(era)?|webcam|view)?|livestream|webcam|24/7|4k|uhd|hd|now|streaming)\b', ' ', t, flags=re.I)
    t = re.sub(r'\s*[-–:,]\s*$', '', re.sub(r'^\s*[-–:,]\s*', '', re.sub(r'\s+', ' ', t))).strip()
    t = re.sub(r'\s*powered by\s+explore\.org.*$|\s*by\s+(camstreamer|earthcam|explore\.org).*$', '', t, flags=re.I)
    t = re.sub(r'explore\.org', '', t, flags=re.I).strip(' -|!' + chr(0x2013) + chr(0x2014))
    return t or owner


def short(name):
    s = re.split(r'\s[-–:]\s|,\s', name)[0].strip()
    return s if len(s) <= 26 else s[:25].rstrip() + '…'


def main():
    seen, cams = set(), []
    in_city = lambda text, inc, exc: re.search(inc, text, re.I) and not re.search(exc, text, re.I)

    # 1. Audit existing catalogued YT feeds first — surviving ones have proven long-term uptime!
    today = time.strftime('%Y-%m-%d')
    existing_candidates, old_made = [], ''
    if OUT.exists():
        try:
            old = json.loads(OUT.read_text())
            old_made = old.get('made', '')
            for g in old.get('groups', []):
                for k in g.get('kids', []):
                    for c in k.get('kids', []):
                        if c.get('k') == 'yt' and c['id'] not in seen:
                            seen.add(c['id'])
                            existing_candidates.append({
                                'id': c['id'], 'title': c.get('t', ''), 'owner': c.get('by', ''),
                                'cat': g['n'] if g['n'] in CATEGORIES or g['n'] == 'four cities' else 'cities',
                                'city': k['n'] if g['n'] == 'four cities' and k['n'] in CITIES else None,
                                'll': c.get('ll'), 'pl': c.get('pl'),
                            })
        except Exception as e:
            print('  could not read existing catalogue:', e, flush=True)
    if existing_candidates:
        if old_made == today:
            print(f'Keeping {len(existing_candidates)} YT feeds already live-audited today ({today})...', flush=True)
            kept_old = existing_candidates
        else:
            print(f'Auditing {len(existing_candidates)} existing YT feeds for live+embeddable status...', flush=True)
            with cf.ThreadPoolExecutor(6) as ex:
                alive_flags = list(ex.map(lambda c: verify_yt_live(c['id']), existing_candidates))
            kept_old = [c for c, ok in zip(existing_candidates, alive_flags) if ok]
            print(f'  kept {len(kept_old)}/{len(existing_candidates)} proven still-live YT feeds', flush=True)
        seen = {c['id'] for c in kept_old}
        cams.extend(kept_old)

    # 2. Discover fresh live streams across all categories & perennial networks (parallelized)
    jobs = [(cat, q) for cat, queries in CATEGORIES.items() for q in queries]
    print(f'Searching {len(jobs)} YouTube live queries...', flush=True)
    new_cands = []
    with cf.ThreadPoolExecutor(6) as ex:
        for (cat, q), got in zip(jobs, ex.map(lambda jq: search(jq[1]), jobs)):
            kept = 0
            for v in got:
                text = v['title'] + ' ' + v['owner']
                if not v['live'] or v['id'] in seen or BAD.search(text) or CHANNEL_BAD.search(v['owner']) or not GOOD.search(text):
                    continue
                seen.add(v['id'])
                where = next((c for c, rx in SORT if re.search(rx, v['title'], re.I)), cat)
                if where == 'space' and not SPACE_OK.search(v['owner']):
                    continue
                new_cands.append({**v, 'cat': where})
                kept += 1
            if kept:
                print(f'  {cat:13} {q:36} -> +{kept}', flush=True)

    city_jobs = [(city, q, inc, exc) for city, (queries, inc, exc) in CITIES.items() for q in queries]
    with cf.ThreadPoolExecutor(6) as ex:
        for (city, q, inc, exc), got in zip(city_jobs, ex.map(lambda jq: search(jq[1]), city_jobs)):
            for v in got:
                text = v['title'] + ' ' + v['owner']
                if not v['live'] or v['id'] in seen or CITY_BAD.search(text) or not in_city(text, inc, exc) or not (GOOD.search(text) or re.search(r'live', text, re.I)):
                    continue
                seen.add(v['id'])
                new_cands.append({**v, 'cat': 'four cities', 'city': city})

    for c in new_cands:
        if 'city' not in c:
            c['city'] = next((city for city, (_, inc, exc) in CITIES.items() if in_city(c['title'] + ' ' + c['owner'], inc, exc)), None)
            if c['city']:
                c['cat'] = 'four cities'

    print(f'Checking embeddability of {len(new_cands)} newly discovered LIVE YT feeds via oEmbed...', flush=True)
    with cf.ThreadPoolExecutor(12) as ex:
        ok = list(ex.map(lambda c: oembed_embeddable(c['id']), new_cands))
    verified_new = [c for c, e in zip(new_cands, ok) if e]
    print(f'  verified {len(verified_new)}/{len(new_cands)} new live+embeddable YT feeds', flush=True)
    cams.extend(verified_new)
    print(f'Total verified live YT feeds: {len(cams)}', flush=True)

    def make_yt_leaf(c):
        title = clean(c['title'], c['owner'])
        leaf = {'k': 'yt', 'id': c['id'], 'n': short(title), 't': title, 'by': c['owner']}
        if c.get('ll') and c.get('pl'):
            leaf['ll'] = c['ll']
            leaf['pl'] = c['pl']
        return leaf

    groups = []
    # Four cities first + verified Caltrans San Francisco / Bay Area live HLS cams
    city_kids = []
    sf_hls = fetch_caltrans_district(4, max_cams=35, county_filter={'San Francisco', 'Marin', 'Alameda', 'San Mateo'})
    for city in CITIES:
        leaves = [make_yt_leaf(c) for c in cams if c.get('city') == city][:40]
        if city == 'san francisco':
            leaves.extend(sf_hls)
        if leaves:
            city_kids.append({'n': city, 'kids': leaves})
    if city_kids:
        groups.append({'n': 'four cities', 'kids': city_kids})

    # Additional permanent always-live Caltrans HLS districts across California
    ca_sierra = fetch_caltrans_district(3, max_cams=30)
    ca_coast = fetch_caltrans_district(5, max_cams=35)
    ca_la = fetch_caltrans_district(7, max_cams=30)
    ca_sd = fetch_caltrans_district(11, max_cams=25)
    ca_oc = fetch_caltrans_district(12, max_cams=25)

    for cat in CATEGORIES:
        mine = [c for c in cams if c['cat'] == cat]
        by_owner = {}
        for c in mine:
            by_owner.setdefault(c['owner'], []).append(c)
        kids, loose = [], []
        for owner, cs in sorted(by_owner.items(), key=lambda kv: -len(kv[1])):
            leaves = [make_yt_leaf(c) for c in cs[:24]]
            if len(leaves) >= 3:
                kids.append({'n': owner, 'kids': leaves})
            else:
                loose += leaves
        for i in range(0, len(loose), 6):
            kids.append({'n': '', 'kids': loose[i:i + 6]})
        if cat == 'land & sea':
            if ca_coast:
                kids.append({'n': 'Caltrans Central Coast', 'kids': ca_coast})
            if ca_sierra:
                kids.append({'n': 'Caltrans Sierra & Tahoe', 'kids': ca_sierra})
            if ca_oc:
                kids.append({'n': 'Caltrans Orange Coast', 'kids': ca_oc})
        elif cat == 'cities':
            if ca_la:
                kids.append({'n': 'Caltrans Los Angeles', 'kids': ca_la})
            if ca_sd:
                kids.append({'n': 'Caltrans San Diego', 'kids': ca_sd})
        if kids:
            groups.append({'n': cat, 'kids': kids})

    # Central & Greater London's always-live TfL JamCams + roulette
    tfl = json.loads(get('https://api.tfl.gov.uk/Place/Type/JamCam'))
    central = re.compile(r'Piccadilly|Trafalgar|Parliament|Tower Br|Marble Arch|Westminster|Oxford St|Regent St|Strand|Euston|Kings Cross|Camden|Hyde Park|Victoria|Waterloo|London Bridge|Embankment|Aldwych|Holborn|Old St|Elephant|Vauxhall|Knightsbridge|Blackfriars|Southwark|Shoreditch|Notting Hill|Baker St|Park Lane|Hammersmith|Chelsea|Battersea|Greenwich|Brixton|Angel|Islington|Whitechapel|Aldgate|Lambeth|Bank|Mansion House|Cannon St|Ludgate|Fleet St|Charing Cross|Haymarket|Pall Mall|Mall\b|Bayswater|Edgware Rd|Marylebone|Tottenham Ct', re.I)
    london, rest = [], []
    for c in tfl:
        props = {p['key']: p['value'] for p in c.get('additionalProperties', [])}
        if props.get('available') == 'true' and props.get('videoUrl'):
            entry = {
                'k': 'tfl', 'id': c['id'].replace('JamCams_', ''),
                'n': short(c['commonName']), 't': c['commonName'] + ', London',
                'by': 'TfL jam cam',
                'll': [round(float(c['lat']), 3), round(float(c['lon']), 3)], 'pl': 'London',
            }
            if central.search(c['commonName']):
                london.append(entry)
            else:
                rest.append(entry)
    london = sorted(london, key=lambda x: x['t'])[:100] + sorted(rest, key=lambda x: x['t'])[::3][:220]
    lkids = [{'n': 'roulette', 'kids': [{'k': 'surf', 'id': 'all', 'n': 'cam roulette', 't': 'somewhere in London', 'by': 'every TfL jam cam, a clip at a time', 'll': [51.507, -0.128], 'pl': 'London'}]}]
    lkids += [{'n': '', 'kids': london[i:i + 8]} for i in range(0, len(london), 8)]
    groups.append({'n': 'london streets', 'kids': lkids})
    groups.append({'n': 'streams', 'kids': [{'n': 'twitch', 'kids': [
        {'k': 'tw', 'id': 'lofigirl', 'n': 'lofi girl', 't': 'lofi girl', 'by': 'twitch.tv/lofigirl', 'll': [48.857, 2.352], 'pl': 'Paris'},
        {'k': 'tw', 'id': 'lofi_loungee', 'n': 'lofi lounge', 't': 'lofi lounge', 'by': 'twitch.tv/lofi_loungee'},
        {'k': 'tw', 'id': 'emptyveetv', 'n': 'empty tv', 't': 'empty tv', 'by': 'twitch.tv/emptyveetv'},
    ]}]})
    data = {'made': time.strftime('%Y-%m-%d'), 'groups': groups}

    # Geolocate everything without exact GPS coordinates (tools/ether-geo.py)
    import importlib.util
    spec = importlib.util.spec_from_file_location('ether_geo', Path(__file__).with_name('ether-geo.py'))
    geo = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(geo)
    placed, unknown = geo.geolocate(data)
    print(f'placed {placed} cams on the map, {unknown} somewhere unknown', flush=True)

    # Regional expansion for underrepresented corners of the world (tools/ether-regions.py)
    spec = importlib.util.spec_from_file_location('ether_regions', Path(__file__).with_name('ether-regions.py'))
    regions = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(regions)
    regions.extend(data)

    total = sum(len(k['kids']) for g in data['groups'] for k in g['kids'])
    OUT.write_text(json.dumps(data, ensure_ascii=True, separators=(',', ':')))
    print(f'wrote {OUT} with {total} verified live cams in {len(data["groups"])} groups', flush=True)


if __name__ == '__main__':
    main()
