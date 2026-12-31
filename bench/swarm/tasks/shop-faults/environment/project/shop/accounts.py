import hashlib
import hmac
import os

LINK_LASTS = 900
TRIES = 5
LOCK_LASTS = 600


class Accounts:
    def __init__(self):
        self._people = {}
        self._links = {}

    @staticmethod
    def _name(mail):
        return mail.strip()

    @staticmethod
    def _hash(password, salt):
        return hashlib.pbkdf2_hmac("sha256", password.encode(), salt, 1000)

    def create(self, mail, password):
        name = self._name(mail)
        if name in self._people:
            raise ValueError("there is an account already")
        salt = os.urandom(16)
        self._people[name] = {"salt": salt, "hash": self._hash(password, salt), "wrong": 0, "locked": None}

    def login(self, mail, password, now):
        person = self._people.get(self._name(mail))
        if person is None:
            return False
        if person["locked"] is not None:
            if now < person["locked"]:
                return False
            person["locked"], person["wrong"] = None, 0
        if hmac.compare_digest(person["hash"], self._hash(password, person["salt"])):
            person["wrong"] = 0
            return True
        person["wrong"] += 1
        if person["wrong"] >= TRIES:
            person["locked"] = now
        return False

    def link(self, mail, now):
        name = self._name(mail)
        if name not in self._people:
            raise KeyError(name)
        token = os.urandom(16).hex()
        self._links[token] = (name, now)
        return token

    def login_with_link(self, token, now):
        """The address of the account, or None."""
        name, made = self._links.pop(token, (None, 0))
        return name
