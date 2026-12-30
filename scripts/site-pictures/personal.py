"""The made-up characters' contracts and mail, for the pictures of the
Notifications window.
"""

import time

from notifications import ANA, BRAM, CLEO, DAY, HOUR, MIRA, NOW, SYSTEMS

JITA, AMARR = 60003760, 60008494
EXAMPLE_CORP, FREIGHT, LIST = 98000001, 98000004, 145000001
TESS, JORIN = 90000301, 90000302
DRAKE, SABRE, PASTE, SHIELD, MISSILE, CONTROL = 24698, 22456, 28668, 3831, 209, 2048


def date(ago):
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(NOW - ago))


def contract(number, kind, status, issuer, assignee, issued, **more):
    return dict(
        contract_id=777000 + number,
        type=kind,
        status=status,
        issuer_id=int(issuer),
        issuer_corporation_id=EXAMPLE_CORP,
        assignee_id=assignee,
        acceptor_id=more.pop("acceptor", 0),
        availability="personal",
        for_corporation=False,
        start_location_id=more.pop("start", JITA),
        date_issued=date(issued),
        date_expired=date(more.pop("expires", issued - 14 * DAY)),
        **{key: date(at) if key.startswith("date_") else at for key, at in more.items()},
    )


def done(number, issuer, ago, price):
    at = dict(date_accepted=ago, date_completed=ago)
    return contract(number, "item_exchange", "finished", issuer, TESS, ago + DAY, acceptor=TESS, price=price, **at)


COURIER = dict(price=0.0, reward=18e6, collateral=9e8, end_location_id=AMARR, days_to_complete=3)
CONTRACTS = {
    ANA: [
        done(1, ANA, 16 * 60, 62e6),
        contract(2, "courier", "in_progress", ANA, FREIGHT, 5 * HOUR, acceptor=FREIGHT, date_accepted=2 * HOUR, **COURIER),
        contract(3, "item_exchange", "outstanding", TESS, int(ANA), 34 * 60, price=71e6),
    ],
    BRAM: [
        contract(4, "courier", "failed", BRAM, FREIGHT, 6 * DAY, acceptor=FREIGHT, date_accepted=4 * DAY, date_completed=DAY + HOUR, **COURIER),
        contract(5, "item_exchange", "rejected", BRAM, JORIN, 3 * DAY, price=5e6, date_completed=DAY + 2 * HOUR),
    ],
    CLEO: [done(10 + n, CLEO, 3 * HOUR + n * 60, 14e6) for n in range(4)],
    MIRA: [contract(6, "item_exchange", "outstanding", MIRA, 0, 15 * DAY, expires=DAY + 3 * HOUR, price=95e6)],
}
ITEMS = {
    1: [(DRAKE, 1)],
    3: [(SHIELD, 2), (SABRE, 1), (CONTROL, 1), (MISSILE, 4000), (PASTE, 50), (34, 100), (35, 100)],
    5: [(PASTE, 200)],
    6: [(SABRE, 1), (SHIELD, 2)],
}

ROAM = f"""<font size="12" color="#bfffffff">Hello all,<br><br>we meet on Friday at 19:00 in \
<a href="showinfo:5//{SYSTEMS['HED-GP']}">HED-GP</a> and go north from there. \
<b>Bring something fast.</b> Fits are at <a href="https://example.com/fits">the usual place</a>.<br><br>\
Ask <a href="showinfo:1377//{JORIN}">Jorin Sample</a> if you need a ship.<br><br>Fly safe,<br>Tess</font>"""
CORP, ALLIANCE = (EXAMPLE_CORP, "corporation"), (99000001, "alliance")
# How long ago, from whom, the subject, to whom, whether it's read, its text.
MAILS = [
    (9 * 60, TESS, "Roam on Friday", [CORP], [ANA, BRAM, CLEO, MIRA], False, ROAM),
    (48 * 60, JORIN, "Your Drake", [(int(ANA), "character")], [ANA], False, "It's in the hangar.<br>Thanks!"),
    (4 * HOUR, 90000101, "Teapots, week 51", [(LIST, "mailing_list")], [CLEO], True, "None this week."),
    (DAY + 4 * HOUR, FREIGHT, "New rates", [CORP], [ANA, BRAM], True, "<br>".join(f"Route {n}: {n} million" for n in range(1, 61))),
]


def mail(number):
    ago, sender, subject, to, _, is_read, _ = MAILS[number]
    return {
        "mail_id": 5000 + number,
        "from": sender,
        "subject": subject,
        "timestamp": date(ago),
        "is_read": is_read,
        "labels": [],
        "recipients": [dict(recipient_id=i, recipient_type=what) for i, what in to],
    }


def get(path):
    """EVE's answer, if it's one of these that's asked for."""
    match path[path.index("characters") + 1 :] if "characters" in path else []:
        case [who, "contracts"]:
            return CONTRACTS[who]
        case [_, "contracts", number, "items"]:
            items = ITEMS.get(int(number) - 777000, [(CONTROL, 10)])
            return [
                dict(record_id=n, type_id=kind, quantity=count, is_included=True, is_singleton=False)
                for n, (kind, count) in enumerate(items)
            ]
        case [who, "mail"]:
            return [mail(n) for n, m in enumerate(MAILS) if who in m[4]]
        case [_, "mail", "lists"]:
            return [dict(mailing_list_id=LIST, name="Example Teapots")]
        case [_, "mail", number]:
            return dict(mail(int(number) - 5000), body=MAILS[int(number) - 5000][-1])
    return None
