#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/records/invoice.py <<'END_OF_FILE'
from dataclasses import asdict, dataclass, field, fields, replace


@dataclass(order=False)
class Invoice:
    number: int
    customer: str
    cents: int
    paid: bool = False
    notes: list = field(default_factory=list)

    def __post_init__(self):
        for about in fields(self):
            if type(getattr(self, about.name)) is not about.type:
                raise TypeError(f"{about.name} must be of type {about.type.__name__}")
        if self.cents < 0:
            raise ValueError("cents must not be negative")
        self.notes = list(self.notes)

    @classmethod
    def from_dict(cls, data):
        known = {about.name for about in fields(cls)}
        unknown = sorted(set(data) - known)
        if unknown:
            raise ValueError(f"unknown: {', '.join(unknown)}")
        return cls(**data)

    def to_dict(self):
        return asdict(self)


def with_paid(item, value=True):
    return replace(item, paid=value)


def total_cents(items):
    return sum(item.cents for item in items)


def by_customer(items):
    found = {}
    for item in sorted(items, key=lambda item: (-item.cents, item.number)):
        found.setdefault(item.customer, []).append(item)
    return dict(sorted(found.items()))
END_OF_FILE
cat > /app/records/employee.py <<'END_OF_FILE'
from dataclasses import asdict, dataclass, field, fields, replace


@dataclass(order=False)
class Employee:
    name: str
    team: str
    salary: int
    remote: bool = False
    skills: list = field(default_factory=list)

    def __post_init__(self):
        for about in fields(self):
            if type(getattr(self, about.name)) is not about.type:
                raise TypeError(f"{about.name} must be of type {about.type.__name__}")
        if self.salary < 0:
            raise ValueError("salary must not be negative")
        self.skills = list(self.skills)

    @classmethod
    def from_dict(cls, data):
        known = {about.name for about in fields(cls)}
        unknown = sorted(set(data) - known)
        if unknown:
            raise ValueError(f"unknown: {', '.join(unknown)}")
        return cls(**data)

    def to_dict(self):
        return asdict(self)


def with_remote(item, value=True):
    return replace(item, remote=value)


def total_salary(items):
    return sum(item.salary for item in items)


def by_team(items):
    found = {}
    for item in sorted(items, key=lambda item: (-item.salary, item.name)):
        found.setdefault(item.team, []).append(item)
    return dict(sorted(found.items()))
END_OF_FILE
cat > /app/records/vehicle.py <<'END_OF_FILE'
from dataclasses import asdict, dataclass, field, fields, replace


@dataclass(order=False)
class Vehicle:
    plate: str
    brand: str
    km: int
    electric: bool = False
    repairs: list = field(default_factory=list)

    def __post_init__(self):
        for about in fields(self):
            if type(getattr(self, about.name)) is not about.type:
                raise TypeError(f"{about.name} must be of type {about.type.__name__}")
        if self.km < 0:
            raise ValueError("km must not be negative")
        self.repairs = list(self.repairs)

    @classmethod
    def from_dict(cls, data):
        known = {about.name for about in fields(cls)}
        unknown = sorted(set(data) - known)
        if unknown:
            raise ValueError(f"unknown: {', '.join(unknown)}")
        return cls(**data)

    def to_dict(self):
        return asdict(self)


def with_electric(item, value=True):
    return replace(item, electric=value)


def total_km(items):
    return sum(item.km for item in items)


def by_brand(items):
    found = {}
    for item in sorted(items, key=lambda item: (-item.km, item.plate)):
        found.setdefault(item.brand, []).append(item)
    return dict(sorted(found.items()))
END_OF_FILE
cat > /app/records/article.py <<'END_OF_FILE'
from dataclasses import asdict, dataclass, field, fields, replace


@dataclass(order=False)
class Article:
    title: str
    author: str
    words: int
    draft: bool = True
    tags: list = field(default_factory=list)

    def __post_init__(self):
        for about in fields(self):
            if type(getattr(self, about.name)) is not about.type:
                raise TypeError(f"{about.name} must be of type {about.type.__name__}")
        if self.words < 0:
            raise ValueError("words must not be negative")
        self.tags = list(self.tags)

    @classmethod
    def from_dict(cls, data):
        known = {about.name for about in fields(cls)}
        unknown = sorted(set(data) - known)
        if unknown:
            raise ValueError(f"unknown: {', '.join(unknown)}")
        return cls(**data)

    def to_dict(self):
        return asdict(self)


def with_draft(item, value=True):
    return replace(item, draft=value)


def total_words(items):
    return sum(item.words for item in items)


def by_author(items):
    found = {}
    for item in sorted(items, key=lambda item: (-item.words, item.title)):
        found.setdefault(item.author, []).append(item)
    return dict(sorted(found.items()))
END_OF_FILE
cat > /app/records/device.py <<'END_OF_FILE'
from dataclasses import asdict, dataclass, field, fields, replace


@dataclass(order=False)
class Device:
    serial: str
    owner: str
    watts: int
    online: bool = False
    errors: list = field(default_factory=list)

    def __post_init__(self):
        for about in fields(self):
            if type(getattr(self, about.name)) is not about.type:
                raise TypeError(f"{about.name} must be of type {about.type.__name__}")
        if self.watts < 0:
            raise ValueError("watts must not be negative")
        self.errors = list(self.errors)

    @classmethod
    def from_dict(cls, data):
        known = {about.name for about in fields(cls)}
        unknown = sorted(set(data) - known)
        if unknown:
            raise ValueError(f"unknown: {', '.join(unknown)}")
        return cls(**data)

    def to_dict(self):
        return asdict(self)


def with_online(item, value=True):
    return replace(item, online=value)


def total_watts(items):
    return sum(item.watts for item in items)


def by_owner(items):
    found = {}
    for item in sorted(items, key=lambda item: (-item.watts, item.serial)):
        found.setdefault(item.owner, []).append(item)
    return dict(sorted(found.items()))
END_OF_FILE
cat > /app/records/recipe.py <<'END_OF_FILE'
from dataclasses import asdict, dataclass, field, fields, replace


@dataclass(order=False)
class Recipe:
    title: str
    cook: str
    minutes: int
    vegan: bool = False
    steps: list = field(default_factory=list)

    def __post_init__(self):
        for about in fields(self):
            if type(getattr(self, about.name)) is not about.type:
                raise TypeError(f"{about.name} must be of type {about.type.__name__}")
        if self.minutes < 0:
            raise ValueError("minutes must not be negative")
        self.steps = list(self.steps)

    @classmethod
    def from_dict(cls, data):
        known = {about.name for about in fields(cls)}
        unknown = sorted(set(data) - known)
        if unknown:
            raise ValueError(f"unknown: {', '.join(unknown)}")
        return cls(**data)

    def to_dict(self):
        return asdict(self)


def with_vegan(item, value=True):
    return replace(item, vegan=value)


def total_minutes(items):
    return sum(item.minutes for item in items)


def by_cook(items):
    found = {}
    for item in sorted(items, key=lambda item: (-item.minutes, item.title)):
        found.setdefault(item.cook, []).append(item)
    return dict(sorted(found.items()))
END_OF_FILE
