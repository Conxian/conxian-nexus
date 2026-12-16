"""The fixture and the tests that need it must not drift apart (nexus#913)."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
COMPOSE = (ROOT / "docker-compose.yml").read_text()
SCRIPT = (ROOT / "scripts/conformance_fixture.sh").read_text()
INIT = (ROOT / "scripts/conformance_init.sql").read_text()
SUPPORT = (ROOT / "tests/support/conformance_database.rs").read_text()


def service_block(name: str) -> str:
    match = re.search(rf"^  {name}:\n(.*?)(?=^  \S|\Z)", COMPOSE, re.MULTILINE | re.DOTALL)
    assert match, f"compose service {name} is missing"
    return match.group(1)


class FixtureContractTests(unittest.TestCase):
    def test_service_is_disposable_and_separate_from_the_application_database(self):
        block = service_block("conformance")
        self.assertIn("postgres:19", block)
        self.assertIn("conformance_test", block)
        self.assertIn("127.0.0.1:5433:5432", block)
        self.assertIn("conformance_init.sql", block)
        self.assertNotEqual(service_block("postgres"), block)

    def test_init_sql_creates_the_role_the_url_names(self):
        self.assertIn("CREATE ROLE conformance", INIT)
        self.assertIn("ALTER DATABASE conformance_test OWNER TO conformance", INIT)

    def test_script_exports_exactly_the_variables_the_tests_require(self):
        required = set(re.findall(r'env::var\("([A-Z0-9_]+)"\)', SUPPORT))
        self.assertTrue(required, "the Rust fixture stopped reading environment variables")
        for name in required:
            self.assertIn(name, SCRIPT, f"{name} is required by the tests but not exported")
        self.assertIn("postgres://conformance:", SCRIPT)

    def test_script_clears_inherited_libpq_variables(self):
        # A developer shell with PGHOST set would otherwise redirect the
        # destructive tests at a database they did not intend to reset.
        self.assertIn("env -u PGHOST -u PGPORT -u PGUSER -u PGPASSWORD -u PGDATABASE", SCRIPT)

    def test_script_fails_closed_on_an_unknown_subcommand(self):
        self.assertIn("usage:", SCRIPT)
        self.assertIn("exit 2", SCRIPT)


if __name__ == "__main__":
    unittest.main()
