"""Offline small IM snapshots. Requires PyMySQL and, for PostgreSQL, psycopg 3."""
import argparse
import datetime
import json
import os
from pathlib import Path
from urllib.parse import urlsplit, unquote

TABLES = {
    "users": "id username password status created_at updated_at",
    "conversation": "id type name creator_id created_at",
    "message": "id conversation_id sender_id type content created_at",
    "file": "id uploader_id storage_key public_url filename mime_type size_bytes created_at",
    "conversation_participant": "user_id conversation_id role updated_at created_at",
    "friendship": "user_id_1 user_id_2 status requested_by created_at updated_at",
}


def connect():
    url = os.environ["APP_DB_URL"]
    parts = urlsplit(url)
    if parts.scheme in ("postgres", "postgresql"):
        import psycopg
        db = psycopg.connect(url, options="-c timezone=0")
        db.execute("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        return db, True
    if parts.scheme != "mysql" or parts.query or parts.fragment:
        raise ValueError("expected plain mysql:// URL for a trusted private network")
    import pymysql
    db = pymysql.connect(host=parts.hostname, port=parts.port or 4000,
                         user=unquote(parts.username or ""), password=unquote(parts.password or ""),
                         database=parts.path.lstrip("/"), charset="utf8mb4", connect_timeout=5)
    with db.cursor() as cur:
        cur.execute("SELECT TIDB_VERSION()")
        cur.execute("SET time_zone = '+00:00'")
    return db, False


def normalize(value):
    if isinstance(value, datetime.datetime):
        return value.replace(tzinfo=None).isoformat(" ", timespec="microseconds")
    return None if value is None else str(value)


def snapshot(cur, pg):
    result = {}
    for table, names in TABLES.items():
        columns = names.split()
        if pg and table == "message":
            columns[4] = "content::text"
        cur.execute(f"SELECT {','.join(columns)} FROM {table}")
        rows = []
        for record in cur:
            row = list(map(normalize, record))
            if table == "message":
                # Keep JSON text intact, including large numbers and JSON null.
                json.loads(row[4])
            rows.append(row)
        result[table] = sorted(rows, key=lambda r: r[:2])
    return result


def verify(actual, expected):
    for table in TABLES:
        if table == "message":
            from decimal import Decimal
            for data in (actual, expected):
                for row in data[table]:
                    row[4] = json.loads(row[4], parse_float=Decimal)
        if actual[table] != expected[table]:
            raise ValueError(f"snapshot mismatch: {table}")


def run(action, path):
    db, pg = connect()
    try:
        with db.cursor() as cur:
            if action == "init":
                if pg:
                    raise ValueError("init is for empty TiDB databases only")
                cur.execute("SELECT @@tidb_enable_check_constraint, @@foreign_key_checks")
                if not all(map(int, cur.fetchone())):
                    raise ValueError("enable CHECK and foreign key enforcement before init")
                cur.execute("SHOW TABLES")
                if cur.fetchone():
                    raise ValueError("init requires a dedicated empty database")
                sql = Path(__file__).with_name("tidb.sql").read_text(encoding="utf8")
                for statement in sql.split(";"):
                    if statement.strip():
                        cur.execute(statement)
                db.commit()
                return
            data = snapshot(cur, pg)
            if action == "export":
                with path.open("x", encoding="utf8") as out:
                    json.dump(data, out, ensure_ascii=False)
            else:
                expected = json.loads(path.read_text(encoding="utf8"))
                if expected.keys() != TABLES.keys():
                    raise ValueError("unexpected snapshot tables")
                if action == "restore":
                    if any(data.values()):
                        raise ValueError("target must be empty")
                    for table, names in TABLES.items():
                        cols = names.split()
                        slots = ["%s"] * len(cols)
                        if pg and table == "message":
                            slots[4] = "%s::jsonb"
                        sql = f"INSERT INTO {table} ({','.join(cols)}) VALUES ({','.join(slots)})"
                        for row in expected[table]:
                            if len(row) != len(cols):
                                raise ValueError(table)
                            cur.execute(sql, row)
                    data = snapshot(cur, pg)
                verify(data, expected)
                if action == "restore":
                    if pg and data["message"]:
                        cur.execute("SELECT setval(pg_get_serial_sequence('message','id'),MAX(id)) FROM message")
                    db.commit()
            print({k: len(v) for k, v in data.items()})
    finally:
        db.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["init", "export", "restore", "verify"])
    parser.add_argument("file", type=Path, nargs="?")
    args = parser.parse_args()
    if args.action != "init" and not args.file:
        parser.error("snapshot path required")
    run(args.action, args.file)
