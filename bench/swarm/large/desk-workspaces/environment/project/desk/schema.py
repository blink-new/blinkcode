"""The tables."""

TABLES = """
CREATE TABLE companies (id INTEGER PRIMARY KEY, "name" TEXT, "domain" TEXT);
CREATE TABLE contacts (id INTEGER PRIMARY KEY, "company" INTEGER, "name" TEXT, "mail" TEXT);
CREATE TABLE teams (id INTEGER PRIMARY KEY, "name" TEXT, "size" INTEGER);
CREATE TABLE tickets (id INTEGER PRIMARY KEY, "contact" INTEGER, "team" INTEGER, "title" TEXT, "state" TEXT);
CREATE TABLE comments (id INTEGER PRIMARY KEY, "ticket" INTEGER, "author" TEXT, "text" TEXT, "hidden" INTEGER);
CREATE TABLE tags (id INTEGER PRIMARY KEY, "ticket" INTEGER, "word" TEXT);
CREATE TABLE shifts (id INTEGER PRIMARY KEY, "team" INTEGER, "person" TEXT, "start" INTEGER, "end" INTEGER);
CREATE TABLE articles (id INTEGER PRIMARY KEY, "title" TEXT, "body" TEXT, "public" INTEGER);
CREATE TABLE macros (id INTEGER PRIMARY KEY, "name" TEXT, "text" TEXT, "used" INTEGER);
CREATE TABLE surveys (id INTEGER PRIMARY KEY, "ticket" INTEGER, "stars" INTEGER, "words" TEXT);
CREATE TABLE contracts (id INTEGER PRIMARY KEY, "company" INTEGER, "plan" TEXT, "begins" TEXT, "ends" TEXT);
CREATE TABLE invoices (id INTEGER PRIMARY KEY, "company" INTEGER, "cents" INTEGER, "paid" INTEGER);
CREATE TABLE devices (id INTEGER PRIMARY KEY, "contact" INTEGER, "serial" TEXT, "model" TEXT);
CREATE TABLE locations (id INTEGER PRIMARY KEY, "company" INTEGER, "city" TEXT, "street" TEXT);
CREATE TABLE reminders (id INTEGER PRIMARY KEY, "ticket" INTEGER, "at" INTEGER, "done" INTEGER);
CREATE TABLE uploads (id INTEGER PRIMARY KEY, "ticket" INTEGER, "name" TEXT, "bytes" INTEGER);
CREATE TABLE webhooks (id INTEGER PRIMARY KEY, "url" TEXT, "event" TEXT, "failed" INTEGER);
CREATE TABLE views (id INTEGER PRIMARY KEY, "owner" TEXT, "name" TEXT, "query" TEXT);
CREATE TABLE goals (id INTEGER PRIMARY KEY, "team" INTEGER, "name" TEXT, "wanted" INTEGER, "reached" INTEGER);
CREATE TABLE holidays (id INTEGER PRIMARY KEY, "team" INTEGER, "day" TEXT, "name" TEXT);
"""
