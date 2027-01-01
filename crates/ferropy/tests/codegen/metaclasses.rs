use indoc::indoc;

use crate::differential;

#[test]
fn metaclass_new_init_and_introspection() {
    differential::compare(indoc! {r#"
        class Registry(type):
            seen: list[str] = []

            def __new__(
                mcls: type["Registry"],
                name: str,
                bases: tuple[type, ...],
                namespace: dict[str, object],
                tag: str = "default",
            ) -> "Registry":
                cls = super().__new__(mcls, name, bases, namespace)
                Registry.seen.append(f"new:{name}:{len(bases)}:{tag}:{'x' in namespace}")
                return cls

            def __init__(
                cls,
                name: str,
                bases: tuple[type, ...],
                namespace: dict[str, object],
                tag: str = "default",
            ) -> None:
                super().__init__(name, bases, namespace)
                Registry.seen.append(f"init:{cls.__name__}:{tag}")


        class Base(metaclass=Registry, tag="root"):
            x = 1


        class Child(Base, tag="leaf"):
            y = 2


        print("seen", Registry.seen)
        print("type", type(Base) is Registry, type(Child) is Registry)
        print("isinstance", isinstance(Base, Registry), isinstance(Base, type))
        print("issubclass", issubclass(Registry, type))
    "#});
}

#[test]
fn metaclass_call_singleton_and_counting() {
    differential::compare(indoc! {r#"
        from typing import Any


        class Base:
            def __init__(self, value: int) -> None:
                self.value = value


        class Singleton(type):
            cached: dict[type, Base] = {}
            calls = 0

            def __call__(cls, value: int) -> Base:
                Singleton.calls += 1
                if cls not in Singleton.cached:
                    created: Any = super().__call__(value)
                    if isinstance(created, Base):
                        Singleton.cached[cls] = created
                return Singleton.cached[cls]


        class Config(Base, metaclass=Singleton):
            pass


        a = Config(10)
        b = Config(20)
        cls: type[Config] = Config
        c = cls(30)
        print("same", a is b, b is c)
        print("calls", Singleton.calls)
        print("value", a.value, isinstance(a, Config))
    "#});
}

#[test]
fn metaclass_methods_attributes_and_inheritance() {
    differential::compare(indoc! {r#"
        class Meta(type):
            tag = "meta-tag"

            def describe(cls) -> str:
                return f"{Meta.tag}:{cls.__name__}"


        class SubMeta(Meta):
            sub_tag = "sub-tag"

            def full_describe(cls) -> str:
                return f"{SubMeta.sub_tag}:{cls.describe()}"


        class Plain(metaclass=type):
            pass


        class Service(metaclass=SubMeta):
            pass


        class DerivedService(Service):
            pass


        print("plain", type(Plain) is type)
        print("tags", Service.tag, Service.sub_tag)
        print("describe", Service.describe(), DerivedService.full_describe())
        print("issubclass", issubclass(SubMeta, Meta), issubclass(SubMeta, type))
        print("isinstance", isinstance(DerivedService, Meta), isinstance(DerivedService, SubMeta))
    "#});
}
