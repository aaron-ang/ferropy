from ferropy import export


@export
def split(exc: BaseException) -> list[str]:
    seen: list[str] = []
    try:
        raise exc
    except* ValueError as group:
        seen.append(repr(group))
    except* TypeError as group:
        seen.append(repr(group))
        raise RuntimeError("raised") from group
    return seen
