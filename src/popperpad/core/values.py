from __future__ import annotations

import math
import re
from collections.abc import Callable, Iterable, Iterator, Mapping
from dataclasses import dataclass, fields, is_dataclass
from operator import itemgetter
from types import MappingProxyType
from typing import Any, Generic, TypeAlias, TypeVar, cast


V = TypeVar("V")

# The one spelling of a content reference. Use ``fullmatch``.
SHA256_REF_RE = re.compile(r"sha256:[0-9a-f]{64}")

# Fixed limits, so every implementation accepts the same values. They fit native 128-bit and 64-bit integers.
MAX_ATOMS = 2**128 - 1
MAX_TIME_S = 2**64 - 1
# How deep objects and arrays may nest. Without it, Python's stack decides, which differs by version and by caller.
MAX_NESTING = 128


class NestedTooDeeply(ValueError):
    """A value exceeds ``MAX_NESTING``."""


class DeeplyImmutable:
    """Runtime guard for owned, transitively immutable core value graphs.

    ``frozen=True`` blocks ordinary attribute rebinding only. Core values also
    inherit this trusted marker, use slots, own their children, and validate the
    complete reachable graph at construction.
    """

    __slots__ = ()

    def __post_init__(self) -> None:
        for field in fields(self):
            value = getattr(self, field.name)
            if not is_deeply_immutable(value):
                raise TypeError(
                    f"{type(self).__name__}.{field.name} must be deeply immutable"
                )


class ClosedStrEnumMeta(type):
    """Build and seal a finite set of immutable string-valued alternatives."""

    def __new__(
        metaclass: type[ClosedStrEnumMeta],
        name: str,
        bases: tuple[type, ...],
        namespace: dict[str, Any],
    ) -> ClosedStrEnumMeta:
        declaration = dict(namespace)
        symbols = tuple(declaration.pop("_symbols", ()))
        declaration.setdefault("__slots__", ())
        if any(getattr(base, "_closed_enum_members", ()) for base in bases):
            raise TypeError("closed string enums cannot be extended")
        cls = super().__new__(metaclass, name, bases, declaration)

        members: list[ClosedStrEnum] = []
        by_name: dict[str, ClosedStrEnum] = {}
        by_value: dict[str, ClosedStrEnum] = {}
        names_by_value: dict[str, str] = {}
        for entry in symbols:
            if type(entry) is not tuple or len(entry) != 2:
                raise TypeError("closed enum symbols must be (name, value) pairs")
            member_name, member_value = entry
            if type(member_name) is not str or not member_name.isidentifier():
                raise TypeError("closed enum names must be identifiers")
            if type(member_value) is not str:
                raise TypeError("closed enum values must be exact strings")
            if member_name in by_name:
                raise ValueError(f"duplicate closed enum name: {member_name}")
            if member_value in by_value:
                raise ValueError(f"duplicate closed enum value: {member_value}")
            member = str.__new__(cls, member_value)
            if hasattr(member, "__dict__"):
                raise TypeError("closed enum members must not expose writable instance state")
            members.append(member)
            by_name[member_name] = member
            by_value[member_value] = member
            names_by_value[member_value] = member_name
            type.__setattr__(cls, member_name, member)

        type.__setattr__(cls, "_closed_enum_members", tuple(members))
        type.__setattr__(cls, "_closed_enum_by_name", MappingProxyType(by_name))
        type.__setattr__(cls, "_closed_enum_by_value", MappingProxyType(by_value))
        type.__setattr__(cls, "_closed_enum_names_by_value", MappingProxyType(names_by_value))
        type.__setattr__(cls, "_closed_enum_sealed", True)
        return cls

    def __iter__(cls) -> Iterator[ClosedStrEnum]:
        return iter(cls._closed_enum_members)

    def __len__(cls) -> int:
        return len(cls._closed_enum_members)

    def __getitem__(cls, name: str) -> ClosedStrEnum:
        return cls._closed_enum_by_name[name]

    def __contains__(cls, value: object) -> bool:
        return type(value) is cls and value in cls._closed_enum_members

    def __call__(cls, value: object) -> ClosedStrEnum:
        if type(value) is cls:
            return cast(ClosedStrEnum, value)
        if type(value) is not str:
            raise ValueError(f"{value!r} is not a valid {cls.__name__}")
        try:
            return cls._closed_enum_by_value[value]
        except KeyError as error:
            raise ValueError(f"{value!r} is not a valid {cls.__name__}") from error

    def __setattr__(cls, name: str, value: object) -> None:
        if cls.__dict__.get("_closed_enum_sealed", False) or any(
            getattr(base, "_closed_enum_sealed", False) for base in cls.__bases__
        ):
            raise TypeError(f"{cls.__name__} is a sealed closed enum")
        super().__setattr__(name, value)

    def __delattr__(cls, name: str) -> None:
        if cls.__dict__.get("_closed_enum_sealed", False) or any(
            getattr(base, "_closed_enum_sealed", False) for base in cls.__bases__
        ):
            raise TypeError(f"{cls.__name__} is a sealed closed enum")
        super().__delattr__(name)


class ClosedStrEnum(str, DeeplyImmutable, metaclass=ClosedStrEnumMeta):
    """A closed sum encoded as immutable canonical string alternatives.

    Unlike ``enum.Enum``, members have no writable ``__dict__`` and the member
    registry is sealed after class construction. Values retain string equality
    and JSON compatibility while remaining safe inside authority-bearing plans.
    """

    __slots__ = ()
    _symbols = ()

    @property
    def name(self) -> str:
        return type(self)._closed_enum_names_by_value[str(self)]

    @property
    def value(self) -> str:
        return str(self)

    def __repr__(self) -> str:
        return f"<{type(self).__name__}.{self.name}: {str.__repr__(str(self))}>"

    def __setattr__(self, name: str, value: object) -> None:
        raise TypeError(f"{type(self).__name__} members are immutable")

    def __delattr__(self, name: str) -> None:
        raise TypeError(f"{type(self).__name__} members are immutable")

    def __reduce__(self) -> tuple[type[ClosedStrEnum], tuple[str]]:
        return type(self), (self.value,)


@dataclass(frozen=True, slots=True, init=False)
class FrozenDict(DeeplyImmutable, Mapping[str, V], Generic[V]):
    """Small immutable mapping with canonical key order and owned entries.

    The constructor copies the supplied mapping/iterable, rejects duplicate or
    non-string keys, and stores only a tuple. It therefore retains no mutable
    alias to the caller's dictionary.
    """

    _items: tuple[tuple[str, V], ...]

    def __init__(self, source: Mapping[str, V] | Iterable[tuple[str, V]] = ()) -> None:
        if type(source) is FrozenDict:
            pairs = source.items_tuple()
        else:
            pairs = tuple(source.items()) if isinstance(source, Mapping) else tuple(source)
        owned: dict[str, V] = {}
        for key, value in pairs:
            if type(key) is not str:
                raise TypeError("FrozenDict keys must be exact strings")
            if key in owned:
                raise ValueError(f"duplicate FrozenDict key: {key}")
            if not is_deeply_immutable(value):
                raise TypeError(f"FrozenDict value for {key!r} must be deeply immutable")
            owned[key] = value
        object.__setattr__(self, "_items", tuple(sorted(owned.items(), key=lambda item: item[0])))

    def __getitem__(self, key: str) -> V:
        for candidate, value in self._items:
            if candidate == key:
                return value
        raise KeyError(key)

    def __iter__(self) -> Iterator[str]:
        return (key for key, _value in self._items)

    def __len__(self) -> int:
        return len(self._items)

    def items_tuple(self) -> tuple[tuple[str, V], ...]:
        return self._items

    def updated(self, **changes: V) -> FrozenDict[V]:
        next_values = {key: value for key, value in self._items}
        next_values.update(changes)
        return FrozenDict(next_values)


JsonScalar: TypeAlias = None | bool | int | str
JsonValue: TypeAlias = JsonScalar | tuple["JsonValue", ...] | FrozenDict["JsonValue"]


def freeze_json(value: Any, *, path: str = "$") -> JsonValue:
    """Own and recursively freeze an integer-only canonical JSON value.

    Binary floating point is deliberately excluded from committed core values.
    Protocol quantities must use integer atoms or an explicitly encoded decimal
    or rational representation.
    """

    return cast(JsonValue, _own_json(value, path, _frozen_map, tuple, MAX_NESTING))


def plain_json(value: Any) -> Any:
    """Check a value exactly as ``freeze_json`` does, and return ordinary JSON containers."""

    return _own_json(value, "$", _plain_map, list, MAX_NESTING)


# Where a value sits: the caller's path, or the place of its container and its own key or index.
_Place: TypeAlias = "str | tuple[_Place, str | int]"


def _own_json(
    value: Any,
    place: _Place,
    own_map: Callable[[list[tuple[str, Any]]], Any],
    own_array: Callable[[Iterable[Any]], Any],
    levels_left: int,
) -> Any:
    kind = type(value)
    if value is None or kind is str or kind is int or kind is bool:
        return value
    if isinstance(value, ClosedStrEnum):
        return _own_json(value.value, place, own_map, own_array, levels_left)
    if isinstance(value, float):
        if not math.isfinite(value):
            raise ValueError(f"non-finite number at {_shown_place(place)}")
        raise TypeError(
            f"floating-point value at {_shown_place(place)}; encode exact integer atoms or a decimal string"
        )
    if isinstance(value, Mapping):
        if not levels_left:
            raise NestedTooDeeply("object is nested too deeply")
        pairs = []
        for key, child in value.items_tuple() if kind is FrozenDict else value.items():
            if type(key) is not str:
                raise TypeError(f"non-string object key at {_shown_place(place)}")
            pairs.append((key, _own_json(child, (place, key), own_map, own_array, levels_left - 1)))
        return own_map(pairs)
    if kind is list or kind is tuple:
        if not levels_left:
            raise NestedTooDeeply("object is nested too deeply")
        items = []
        for index, child in enumerate(value):
            items.append(_own_json(child, (place, index), own_map, own_array, levels_left - 1))
        return own_array(items)
    raise TypeError(f"unsupported JSON value at {_shown_place(place)}: {kind.__name__}")


def _shown_place(place: _Place) -> str:
    parts: list[str] = []
    while not isinstance(place, str):
        place, part = place
        parts.append(f".{part}" if isinstance(part, str) else f"[{part}]")
    return place + "".join(reversed(parts))


def _plain_map(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    owned = dict(pairs)
    if len(owned) != len(pairs):
        FrozenDict((key, None) for key, _value in pairs)  # raises, and names the repeated key
    return owned


def _frozen_map(pairs: list[tuple[str, Any]]) -> FrozenDict[Any]:
    """Own pairs whose keys and values have just been checked, without walking every value again."""

    owned = object.__new__(FrozenDict)
    object.__setattr__(owned, "_items", tuple(sorted(_plain_map(pairs).items(), key=itemgetter(0))))
    return owned


def thaw_json(value: JsonValue) -> Any:
    """Return ordinary JSON containers at an encoding or I/O boundary."""

    if isinstance(value, FrozenDict):
        return {key: thaw_json(child) for key, child in value.items_tuple()}
    if isinstance(value, tuple):
        return [thaw_json(child) for child in value]
    return value


def is_text(value: object) -> bool:
    """A plain string that has a UTF-8 encoding, so it can be committed and hashed."""

    if type(value) is not str:
        return False
    try:
        value.encode("utf-8")
    except UnicodeEncodeError:
        return False
    return True


def is_time(value: object) -> bool:
    """A whole, non-negative number of seconds within the protocol's limit."""

    return type(value) is int and 0 <= value <= MAX_TIME_S


def is_deeply_immutable(value: Any, *, _seen: frozenset[int] = frozenset()) -> bool:
    if value is None or type(value) in (bool, int, str, bytes, Amount):
        return True
    if isinstance(value, ClosedStrEnum):
        return not hasattr(value, "__dict__") and type(value.value) is str
    value_id = id(value)
    if value_id in _seen:
        return False
    seen = _seen | {value_id}
    children: Iterable[Any]
    if type(value) in (tuple, frozenset):
        children = value
    elif type(value) is FrozenDict:
        children = (child for _key, child in value.items_tuple())
    elif is_dataclass(value) and not isinstance(value, type):
        params = getattr(type(value), "__dataclass_params__", None)
        if not (
            isinstance(value, DeeplyImmutable) and params and params.frozen and not hasattr(value, "__dict__")
        ):
            return False
        children = (getattr(value, field.name) for field in fields(value))
    else:
        return False
    # A plain loop takes one stack frame per level, so every value within MAX_NESTING can be checked.
    for child in children:
        if not is_deeply_immutable(child, _seen=seen):
            return False
    return True


@dataclass(frozen=True, slots=True, order=True)
class Amount(DeeplyImmutable):
    """An exact non-negative protocol quantity measured in declared atoms."""

    atoms: int

    def __post_init__(self) -> None:
        if type(self.atoms) is not int:
            raise TypeError("amount atoms must be an integer")
        if self.atoms < 0:
            raise ValueError("amount atoms must be non-negative")
        if self.atoms > MAX_ATOMS:
            raise ValueError("amount atoms must be below 2**128")
        DeeplyImmutable.__post_init__(self)

    @classmethod
    def zero(cls) -> Amount:
        return cls(0)

    def plus(self, other: Amount) -> Amount:
        return Amount(self.atoms + other.atoms)

    def minus(self, other: Amount) -> Amount:
        if other.atoms > self.atoms:
            raise ValueError("amount subtraction would become negative")
        return Amount(self.atoms - other.atoms)
