-- Disposable fixture for the conformance suite. Never use these credentials
-- anywhere but a throwaway container: the database is reset between runs.
CREATE ROLE conformance LOGIN PASSWORD 'conformance-fixture-only' NOSUPERUSER NOCREATEDB;
ALTER DATABASE conformance_test OWNER TO conformance;
