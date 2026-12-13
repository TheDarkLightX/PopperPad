"""Independent arithmetic referee for one original provider journal."""


def balance(credit: int, spent: int, price: int, own: bool, repeated: bool, checked: bool):
    if not own or not checked or spent > credit:
        return 0, spent
    if repeated:
        return 1, spent
    if price <= 0 or spent + price > credit:
        return 0, spent
    return 2, spent + price
