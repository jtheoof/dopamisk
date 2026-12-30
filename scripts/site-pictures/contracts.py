"""The made-up characters' contracts, for the pictures of the Contracts
window. The people and the places are those of the Notifications window's.
"""

import personal
from notifications import ANA, BRAM, CLEO, DAY, HOUR, MIRA, NAMES, SYSTEMS
from personal import AMARR, CONTROL, DRAKE, FREIGHT, JITA, MISSILE, PASTE, SABRE, SHIELD, TESS

ODO = 90000103
HAVEN = 1000000000011
CARACAL, GILA, HULK, TRITANIUM = 621, 17715, 22544, 34
NAMES["character"][90000303] = "Vic Mockup"
VIC = 90000303


def contract(number, kind, status, issuer, assignee, issued, **more):
    made = personal.contract(number, kind, status, issuer, assignee, issued, **more)
    return dict(made, availability="personal" if assignee else "public")


def exchange(number, status, issuer, assignee, left, price, **more):
    return contract(number, "item_exchange", status, issuer, assignee, 3 * DAY, expires=-left, price=price, **more)


def courier(number, status, issuer, assignee, reward, start, end, **more):
    return contract(
        number, "courier", status, issuer, assignee, 2 * DAY, start=start, end_location_id=end,
        price=0.0, reward=reward, collateral=reward * 40, volume=62500.0, days_to_complete=3, **more,
    )


def done(number, issuer, to, ago, price):
    at = dict(date_accepted=ago, date_completed=ago)
    return contract(number, "item_exchange", "finished", issuer, to, ago + DAY, acceptor=to, price=price, **at)


HULL = "Fleet Sabre for Friday"
ALL = [
    exchange(1, "outstanding", ANA, 0, -3 * HOUR, 14e6),
    exchange(2, "rejected", ANA, int(MIRA) + 100000, DAY, 250e3, start=AMARR, date_completed=DAY + HOUR),
    exchange(3, "outstanding", ODO, int(BRAM), 19 * HOUR, 95e6, start=HAVEN, title=HULL),
    exchange(4, "outstanding", ANA, 0, 2 * DAY + 4 * HOUR, 62e6),
    courier(5, "outstanding", CLEO, 0, 18e6, JITA, HAVEN, expires=-(5 * DAY + 2 * HOUR)),
    exchange(6, "outstanding", ANA, int(BRAM), 6 * DAY + 8 * HOUR, 0.0, start=AMARR),
    contract(7, "auction", "outstanding", CLEO, 0, 2 * DAY, expires=-12 * DAY, start=AMARR, price=150e6, buyout=210e6),
    courier(8, "in_progress", TESS, int(ANA), 24e6, JITA, HAVEN, acceptor=int(ANA), date_accepted=DAY + 3 * HOUR),
    courier(9, "in_progress", BRAM, FREIGHT, 9e6, HAVEN, AMARR, acceptor=FREIGHT, date_accepted=22 * HOUR),
    done(20, MIRA, TESS, 40 * 60, 71e6),
    done(21, ODO, int(MIRA), 5 * HOUR, 12e6),
    *(done(22 + n, CLEO, VIC, (n + 1) * DAY + 2 * HOUR, 14e6) for n in range(12)),
]
ALL[1]["assignee_id"] = VIC
FIT = [(SABRE, 1), (SHIELD, 2), (CONTROL, 1), (MISSILE, 4000), (PASTE, 50), (TRITANIUM, 100)]
FIT += [(35, 5200), (36, 1800), (37, 640), *((kind, 1) for kind in (38, 39, 40))]
ITEMS = {
    1: [(CARACAL, 1)],
    2: [(PASTE, 1)],
    3: FIT,
    4: [(DRAKE, 1)],
    6: [(TRITANIUM, 1)],
    7: [(GILA, 1)],
    20: [(HULK, 1)],
    21: [(MISSILE, 4000)],
}


def get(path):
    """EVE's answer, if it's one of these that's asked for."""
    match path[path.index("universe" if "universe" in path else "characters") :] if len(path) > 2 else []:
        case ["characters", who, "contracts"]:
            sides = "issuer_id", "assignee_id", "acceptor_id"
            return [c for c in ALL if int(who) in [c[side] for side in sides]]
        case ["characters", _, "contracts", number, "items"]:
            items = ITEMS.get(int(number) - 777000, [(CONTROL, 10)])
            return [
                dict(record_id=n, type_id=kind, quantity=count, is_included=True, is_singleton=False)
                for n, (kind, count) in enumerate(items)
            ]
        case ["characters", _, "contracts", "777007", "bids"]:
            bids = (ODO, 165e6, 20 * 60), (VIC, 160e6, 5 * HOUR), (TESS, 150e6, DAY + HOUR)
            return [
                dict(bid_id=n, bidder_id=who, amount=isk, date_bid=personal.date(ago))
                for n, (who, isk, ago) in enumerate(bids)
            ]
        case ["universe", "structures", number] if int(number) == HAVEN:
            return dict(name="HED-GP - Example Haven", solar_system_id=SYSTEMS["HED-GP"], owner_id=98000001, type_id=35832)
        case ["characters", _, "notifications" | "mail"]:
            return []
    return None
