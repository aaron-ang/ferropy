use indoc::indoc;

use crate::differential;

#[test]
fn data_descriptor_with_get_set_delete_and_set_name() {
    differential::compare(indoc! {r#"
        from typing import overload


        class Positive:
            def __init__(self) -> None:
                self.slot = ""
                self.log: list[str] = []

            def __set_name__(self, owner: type, name: str) -> None:
                self.slot = f"_{name}"
                self.log.append(f"name:{owner.__name__}.{name}")

            @overload
            def __get__(self, instance: None, owner: type) -> "Positive": ...

            @overload
            def __get__(self, instance: "Item", owner: type) -> int: ...

            def __get__(self, instance: "Item | None", owner: type | None = None) -> "Positive | int":
                owner_name = owner.__name__ if owner is not None else "None"
                if instance is None:
                    self.log.append(f"get:None:{owner_name}")
                    return self
                self.log.append(f"get:obj:{owner_name}")
                return getattr(instance, self.slot)

            def __set__(self, instance: "Item", value: int) -> None:
                if value <= 0:
                    raise ValueError("must be positive")
                self.log.append(f"set:{value}")
                setattr(instance, self.slot, value)

            def __delete__(self, instance: "Item") -> None:
                self.log.append("delete")
                delattr(instance, self.slot)


        class Item:
            price = Positive()

            def __init__(self, price: int) -> None:
                self._price = 0
                self.price = price


        class SpecialItem(Item):
            def base_price(self) -> int:
                return super().price


        item = Item(10)
        print("initial", item.price)
        item.price += 5
        print("after +=", item.price)
        print("hasattr", hasattr(item, "price"))
        del item.price
        print("hasattr after del", hasattr(item, "price"))
        setattr(item, "price", 20)
        key = "price"
        print("computed getattr", getattr(item, key))

        sub = SpecialItem(7)
        print("sub", sub.price, sub.base_price())
        desc = Item.price
        sub_desc = SpecialItem.price
        print("same desc", desc is sub_desc)
        print("log", desc.log)
    "#});
}

#[test]
fn non_data_descriptor_yields_to_instance_attribute() {
    differential::compare(indoc! {r#"
        class Default:
            def __init__(self, value: int) -> None:
                self.value = value
                self.calls = 0

            def __get__(self, instance: object | None, owner: type) -> int:
                self.calls += 1
                if instance is None:
                    return -1
                return self.value


        class Config:
            limit = Default(100)


        a = Config()
        b = Config()
        print("class", Config.limit)
        print("initial", a.limit, b.limit)
        setattr(a, "limit", 42)
        print("shadowed", a.limit, b.limit)
        delattr(a, "limit")
        print("restored", a.limit, b.limit)
    "#});
}

#[test]
fn data_descriptor_without_delete_raises_attribute_error() {
    differential::compare_error(indoc! {r#"
        class WriteOnly:
            def __get__(self, instance: object | None, owner: type) -> int:
                return 1

            def __set__(self, instance: object, value: int) -> None:
                pass


        class Box:
            x = WriteOnly()


        b = Box()
        b.x = 5
        del b.x
    "#});
}

#[test]
fn data_descriptor_without_set_raises_attribute_error() {
    differential::compare_error(indoc! {r#"
        class DeleteOnly:
            def __get__(self, instance: object | None, owner: type) -> int:
                return 1

            def __delete__(self, instance: object) -> None:
                pass


        class Box:
            x = DeleteOnly()


        b = Box()
        setattr(b, "x", 5)
    "#});
}
