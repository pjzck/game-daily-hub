CREATE TABLE ledger_entries (
    id BLOB NOT NULL PRIMARY KEY,
    game TEXT NOT NULL,
    date TEXT NOT NULL,
    title TEXT NOT NULL,
    amount_cents INTEGER NOT NULL CHECK (amount_cents BETWEEN 1 AND 9007199254740991),
    note TEXT NOT NULL
) STRICT;
