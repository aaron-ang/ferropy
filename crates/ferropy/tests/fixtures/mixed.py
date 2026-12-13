import json


def total_price(prices: list[float], tax_rate: float) -> float:
    subtotal = 0.0
    for price in prices:
        subtotal += price
    return round(subtotal * (1 + tax_rate), 2)


def untyped(x):
    return x + 1


config = json.loads("{}")
