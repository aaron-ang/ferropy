"""Calls of definitions that the strict gate rejects, by every path to them."""

import asyncio

import origin
import origin as source
import relay
from origin import Base as First, main, steps
from relay import Derived, again, again as renamed, later

main()
origin.main()
source.main()
relay.again()
relay.origin.main()
print(list(map(relay.again, [["mapped"]])))
print(First().method(), First().size)
print(Derived().method(), Derived().size, relay.Derived().method())
print(list(steps()), [step for step in origin.steps()])

alias = renamed
print(alias(), sorted([2, 1], key=lambda value: value * origin.main()))


class Local(relay.Base):
    pass


print(Local().method())


def call() -> int:
    return again() + 1


def call_attribute() -> int:
    try:
        return source.main() + relay.assigned() + relay.owned()
    finally:
        print("finally")


def call_default(value: int = again()) -> int:
    return value


def call_local_import() -> int:
    from relay import again as local

    return local()


def read(value: origin.Base) -> int:
    return value.method() + value.size


async def wait() -> int:
    return await later() + await relay.origin.later()


print(call(), call_attribute(), call_default(), call_local_import())
print(read(origin.Base()), read(Derived()))
print(asyncio.run(wait()))
