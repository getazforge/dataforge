"""Run SQL (or shell expressions for MongoDB, commands for Redis) against the audit test databases (docker compose project `dfaudit`).

Only the synthetic test servers are addressed: loopback ports from
tests/conformance/env/docker-compose.yml. The password is the test
password of that compose file and can be overridden with DFAUDIT_PASSWORD.
"""
import os, shlex, sqlite3, subprocess, tempfile

PW = os.environ.get("DFAUDIT_PASSWORD", "Audit_pass1!")


class SqlError(Exception):
    pass


def _run(cmd, env=None, stdin=None):
    p = subprocess.run(cmd, capture_output=True, text=True, env=env, input=stdin)
    out = (p.stdout or "") + (p.stderr or "")
    return p.returncode, p.stdout, out


def _rows(text, sep="|", keep_empty=False):
    if text == "":
        return []
    lines = text[:-1].split("\n") if text.endswith("\n") else text.split("\n")
    return [line.split(sep) for line in lines if keep_empty or line != ""]


def _pg(port, extra=None):
    def run(sql):
        env = dict(os.environ, PGPASSWORD=PW, **(extra or {}))
        rc, out, both = _run(["psql", "-X", "-h", "127.0.0.1", "-p", str(port), "-U", "audit", "-d", "shop",
                              "-q", "-At", "-F", "|", "-v", "ON_ERROR_STOP=1", "-v", "VERBOSITY=verbose", "-c", sql], env)
        if rc != 0:
            raise SqlError(both.strip())
        return _rows(out, keep_empty=True)
    return run


def _my(container, client):
    def run(sql):
        rc, out, both = _run(["docker", "exec", "-i", container, client, "-uroot", "-p" + PW, "-N", "-B", "-e", sql])
        both = "\n".join(l for l in both.splitlines() if "Using a password" not in l)
        if rc != 0:
            raise SqlError(both.strip())
        return _rows(out, "\t")
    return run


def _mssql(sql):
    rc, out, both = _run(["docker", "exec", "-i", "dfaudit-mssql", "/opt/mssql-tools18/bin/sqlcmd", "-C", "-S", "localhost",
                          "-U", "sa", "-P", PW, "-h", "-1", "-W", "-s", "|", "-b", "-Q", "set nocount on; " + sql])
    if rc != 0 or "Msg " in both:
        raise SqlError(both.strip())
    return _rows(out)


class _Sqlite:
    """A fresh scratch database per case (file on disk, removed on close)."""

    def __init__(self):
        d = os.environ.get("DFAUDIT_TMP") or os.path.expanduser("~/.cache/dataforge-audit/tmp")
        os.makedirs(d, exist_ok=True)
        fd, self.path = tempfile.mkstemp(suffix=".sqlite", dir=d)
        os.close(fd)
        self.con = sqlite3.connect(self.path, isolation_level=None)

    def __call__(self, sql):
        try:
            cur = self.con.execute(sql)
            return [["" if v is None else str(v) for v in r] for r in cur.fetchall()]
        except sqlite3.Error as e:
            raise SqlError(str(e))

    def close(self):
        self.con.close()
        os.remove(self.path)


def _mongo(js):
    """`js` is one shell expression; the row returned is its value as relaxed JSON."""
    rc, out, both = _run(["docker", "exec", "-i", "dfaudit-mongo", "mongosh", "--quiet", "-u", "audit", "-p", PW,
                          "--authenticationDatabase", "admin", "shop", "--eval",
                          "print(EJSON.stringify(%s, {relaxed: true}))" % js])
    if rc != 0 or "Error" in both.split("\n")[0]:
        raise SqlError(both.strip())
    return [[out.strip()]]


def _redis(command):
    """`command` is one command line; each reply line is a row."""
    rc, out, both = _run(["docker", "exec", "-i", "dfaudit-redis", "redis-cli"] + shlex.split(command))
    if rc != 0 or out.startswith("(error)") or out.startswith("ERR"):
        raise SqlError(both.strip())
    return _rows(out, "\x00", keep_empty=True)


def connect(engine):
    if engine == "postgres":
        return _pg(55432)
    if engine == "postgres-tls":
        return _pg(55433, {"PGSSLMODE": "require"})
    if engine == "mysql":
        return _my("dfaudit-mysql", "mysql")
    if engine == "mariadb":
        return _my("dfaudit-mariadb", "mariadb")
    if engine == "mssql":
        return _mssql
    if engine == "sqlite":
        return _Sqlite()
    if engine == "mongodb":
        return _mongo
    if engine == "redis":
        return _redis
    raise SqlError("no SQL oracle for engine " + engine)
