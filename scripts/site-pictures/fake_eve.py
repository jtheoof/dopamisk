# A made-up EVE inside the box: it only knows which ship the made-up characters fly and what's counted in each system, in the box for the Notifications window what it told them, in the one for Contracts those, in the one for the Intel Scanner a Local full of pilots, and in the one for Opportunities their corporations' projects. Its key is made here, at each start.
import json, os, sys, time, base64, http.server, pathlib
from cryptography.hazmat.primitives.asymmetric import ec, utils
from cryptography.hazmat.primitives import hashes

K = ec.generate_private_key(ec.SECP256R1())


def b(x):
    return base64.urlsafe_b64encode(x).rstrip(b"=").decode()


N = K.public_key().public_numbers()
CL = "f17f6d5478a74631bd26060f3a765e00"
L = {
    i: json.loads(p.read_text())
    for p in pathlib.Path("/box/home/logins").iterdir()
    for i in [p.name]
}


def token(i):
    h = b(json.dumps(dict(alg="ES256", kid="box", typ="JWT")).encode())
    c = b(
        json.dumps(
            dict(
                iss="https://login.eveonline.com",
                aud=[CL, "EVE Online"],
                sub="CHARACTER:EVE:" + i,
                name=L[i]["name"],
                exp=int(time.time()) + 1200,
                scp=L[i]["scopes"],
            )
        ).encode()
    )
    r, s = utils.decode_dss_signature(K.sign((h + "." + c).encode(), ec.ECDSA(hashes.SHA256())))
    return h + "." + c + "." + b(r.to_bytes(32, "big") + s.to_bytes(32, "big"))


sys.path.insert(0, "/kit")
sys.dont_write_bytecode = True
# Only for the picture of them: the attack would be in Intel and on the map too.
notes = None
if os.environ.get("THEME") == "contracts":
    import notifications as notes
    import contracts as personal
if os.environ.get("THEME") == "notifications":
    import notifications as notes
    import personal
pilots = None
if os.environ.get("THEME") == "scanner":
    import local as pilots
held = None
if os.environ.get("THEME") in ("sovereignty", "timers"):
    import sovereignty as held
projects = None
if os.environ.get("THEME") == "opportunities":
    import opportunities as projects

SHIP = {"90000001": 22544, "90000002": 22548, "90000003": 22548, "90000004": 17478}


def counted(path):
    """The last hour's jumps and kills in every system, made up. None: it's
    about something else."""
    if path[-1] not in ("system_jumps", "system_kills"):
        return None
    hour = []
    for system, *_ in json.loads(pathlib.Path("/seed/universe.json").read_text())["systems"]:
        some = system * 2654435761 % 2**32 // 2**7
        if path[-1] == "system_jumps":
            hour.append(dict(system_id=system, ship_jumps=some % 97))
            continue
        ships = max(0, some // 97 % 9 - 4)
        hour.append(
            dict(
                system_id=system,
                ship_kills=ships,
                pod_kills=ships // 2,
                npc_kills=some // 900 % 1400,
            )
        )
    return hour


def who(head):
    """The character whose token this is, if there's one."""
    if not head:
        return None
    claims = head.split(".")[1]
    claims = base64.urlsafe_b64decode(claims + "=" * (-len(claims) % 4))
    return int(json.loads(claims)["sub"].split(":")[-1])


class H(http.server.BaseHTTPRequestHandler):
    def out(s, code, o):
        d = json.dumps(o).encode()
        s.send_response(code)
        s.send_header("content-type", "application/json")
        s.send_header("content-length", str(len(d)))
        s.end_headers()
        s.wfile.write(d)
        print(code, s.command, s.path, flush=True)

    def do_GET(s):
        p = s.path.split("?")[0].strip("/").split("/")
        if "jwks" in p:
            return s.out(
                200,
                dict(
                    keys=[
                        dict(
                            kid="box",
                            alg="ES256",
                            kty="EC",
                            crv="P-256",
                            x=b(N.x.to_bytes(32, "big")),
                            y=b(N.y.to_bytes(32, "big")),
                        )
                    ]
                ),
            )
        told = projects and projects.get(s.path, who(s.headers.get("authorization")))
        if told:
            return s.out(*told)
        if p[-1] == "notifications" and os.environ["THEME"] == "notifications":
            return s.out(200, notes.told(p[-2]))
        if notes and (said := personal.get(p)) is not None:
            return s.out(200, said)
        if pilots and (said := pilots.get(p)) is not None:
            return s.out(200, said)
        if held and (said := held.get(p)) is not None:
            return s.out(200, said)
        if (said := counted(p)) is not None:
            return s.out(200, said)
        if p[-1] == "ship":
            return s.out(200, dict(ship_item_id=1, ship_name="Example", ship_type_id=SHIP[p[-2]]))
        s.out(404, dict(error="not here"))

    def do_POST(s):
        d = s.rfile.read(int(s.headers.get("content-length", 0))).decode()
        if notes and s.path.split("?")[0].rstrip("/").endswith("/names"):
            return s.out(200, notes.names(json.loads(d)))
        if pilots and "/oauth/" not in s.path and (d.startswith("[")):
            said = pilots.post(s.path.split("?")[0].rstrip("/"), json.loads(d))
            if said is not None:
                return s.out(200, said)
        if held and s.path.split("?")[0].rstrip("/").endswith("/names"):
            return s.out(200, held.names(json.loads(d)))
        told = projects and projects.post(s.path.split("?")[0].rstrip("/"), d)
        if told:
            return s.out(200, told)
        if s.path.endswith("/token"):
            i = d.split("made-up-")[1].split("&")[0]
            return s.out(
                200,
                dict(
                    access_token=token(i),
                    refresh_token="made-up-" + i,
                    expires_in=1199,
                    token_type="Bearer",
                ),
            )
        s.out(404, dict(error="not here"))

    def log_message(*a):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", 8080), H).serve_forever()
