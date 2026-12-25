use crate::{PostgresGenerator, SCHEMA_SUPPORT_DDL};

/// Append-only, hash-chained audit log (ADR-0007). `seq` is unique per stream (tenant, or the
/// platform stream when `tenant_id` is NULL) and `_bos_audit_chain_head` holds one row per
/// stream that writers lock `FOR UPDATE`, so concurrent appends serialize even on an empty chain.
const AUDIT_LOG_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS "_bos_audit_log" (
    "id" UUID PRIMARY KEY,
    "seq" BIGINT NOT NULL,
    "tenant_id" UUID,
    "company_id" UUID,
    "event_version" INT NOT NULL DEFAULT 1,
    "at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "type" VARCHAR(128) NOT NULL,
    "outcome" VARCHAR(32) NOT NULL DEFAULT 'success',
    "reason" TEXT,
    "actor" JSONB NOT NULL DEFAULT '{}',
    "target" JSONB NOT NULL DEFAULT '{}',
    "details" JSONB NOT NULL DEFAULT '{}',
    "request" JSONB NOT NULL DEFAULT '{}',
    "profile" VARCHAR(32) NOT NULL DEFAULT 'production',
    "prev_hash" VARCHAR(64),
    "hash" VARCHAR(64) NOT NULL
);
DROP INDEX IF EXISTS "idx_bos_audit_log_tenant_seq";
CREATE UNIQUE INDEX IF NOT EXISTS "uq_bos_audit_log_stream_seq"
    ON "_bos_audit_log" ((COALESCE("tenant_id", '00000000-0000-0000-0000-000000000000'::uuid)), "seq");
CREATE INDEX IF NOT EXISTS "idx_bos_audit_log_at" ON "_bos_audit_log" ("at");

CREATE TABLE IF NOT EXISTS "_bos_audit_chain_head" (
    "stream_id" UUID PRIMARY KEY,
    "seq" BIGINT NOT NULL,
    "hash" VARCHAR(64),
    "updated_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
INSERT INTO "_bos_audit_chain_head" ("stream_id", "seq", "hash")
SELECT DISTINCT ON (COALESCE("tenant_id", '00000000-0000-0000-0000-000000000000'::uuid))
       COALESCE("tenant_id", '00000000-0000-0000-0000-000000000000'::uuid), "seq", "hash"
FROM "_bos_audit_log"
ORDER BY COALESCE("tenant_id", '00000000-0000-0000-0000-000000000000'::uuid), "seq" DESC
ON CONFLICT ("stream_id") DO NOTHING;

CREATE OR REPLACE FUNCTION _bos_audit_log_immutable() RETURNS TRIGGER AS $$
BEGIN
    RAISE EXCEPTION 'Table _bos_audit_log is append-only: updates and deletes are prohibited';
END;
$$ LANGUAGE plpgsql;

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'trg_bos_audit_log_immutable') THEN
        CREATE TRIGGER trg_bos_audit_log_immutable
        BEFORE UPDATE OR DELETE ON "_bos_audit_log"
        FOR EACH ROW EXECUTE FUNCTION _bos_audit_log_immutable();
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'trg_bos_audit_log_no_truncate') THEN
        CREATE TRIGGER trg_bos_audit_log_no_truncate
        BEFORE TRUNCATE ON "_bos_audit_log"
        FOR EACH STATEMENT EXECUTE FUNCTION _bos_audit_log_immutable();
    END IF;
END $$;
"#;

/// Columns the expand/contract planner adds to the schema migration journal.
const SCHEMA_JOURNAL_EXTENSIONS_DDL: &str = r#"
ALTER TABLE "_bos_schema_migrations" ADD COLUMN IF NOT EXISTS "pending_contract" JSONB NOT NULL DEFAULT '[]'::jsonb;
ALTER TABLE "_bos_schema_migrations" ADD COLUMN IF NOT EXISTS "contract_applied_at" TIMESTAMPTZ;
"#;

impl PostgresGenerator {
    /// Idempotent DDL for the audit log, its per-stream chain head and the append-only triggers.
    pub fn audit_log_ddl() -> &'static str {
        AUDIT_LOG_DDL
    }

    /// Idempotent DDL adding the pending-contract columns to `_bos_schema_migrations`.
    /// Run after [`SCHEMA_SUPPORT_DDL`].
    pub fn schema_journal_extensions_ddl() -> &'static str {
        SCHEMA_JOURNAL_EXTENSIONS_DDL
    }

    pub fn generate_system_kernel_ddl(&self) -> String {
        let mut sql = String::new();

        sql.push_str("-- ====================================================\n");
        sql.push_str(&format!(
            "-- BOS Core System Kernel & Metadata Catalog Provisioning (Strategy: {})\n",
            self.strategy.as_str()
        ));
        sql.push_str("-- ====================================================\n\n");

        sql.push_str("CREATE EXTENSION IF NOT EXISTS \"uuid-ossp\";\n");
        sql.push_str("CREATE EXTENSION IF NOT EXISTS \"pgcrypto\";\n\n");

        // 1. System Kernel Information Table
        sql.push_str(r#"-- 1. System Kernel Information
CREATE TABLE IF NOT EXISTS "_bos_sys_info" (
    "id" VARCHAR(50) PRIMARY KEY,
    "kernel_version" VARCHAR(50) NOT NULL,
    "schema_version" VARCHAR(50) NOT NULL,
    "status" VARCHAR(50) NOT NULL,
    "storage_strategy" VARCHAR(50) NOT NULL DEFAULT 'shared_rls',
    "provisioned_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "last_upgraded_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE IF EXISTS "_bos_sys_info" ADD COLUMN IF NOT EXISTS "storage_strategy" VARCHAR(50) NOT NULL DEFAULT 'shared_rls';

"#);

        // 2. Installed Packages Registry
        sql.push_str(r#"-- 2. Installed Packages Registry
CREATE TABLE IF NOT EXISTS "_bos_meta_packages" (
    "package_id" VARCHAR(100) PRIMARY KEY,
    "name" VARCHAR(100) NOT NULL,
    "version" VARCHAR(50) NOT NULL,
    "publisher" VARCHAR(100) NOT NULL,
    "status" VARCHAR(20) NOT NULL DEFAULT 'active',
    "checksum" VARCHAR(64) NOT NULL DEFAULT '',
    "signature" TEXT,
    "public_key" TEXT,
    "installed_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE IF EXISTS "_bos_meta_packages" ADD COLUMN IF NOT EXISTS "signature" TEXT;
ALTER TABLE IF EXISTS "_bos_meta_packages" ADD COLUMN IF NOT EXISTS "public_key" TEXT;
ALTER TABLE IF EXISTS "_bos_meta_packages" ADD COLUMN IF NOT EXISTS "dependencies" JSONB NOT NULL DEFAULT '[]'::jsonb;

"#);

        // 3. Core Meta-Objects Catalog
        sql.push_str(r#"-- 3. Core Meta-Objects Catalog
CREATE TABLE IF NOT EXISTS "_bos_meta_objects" (
    "object_id" UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    "object_type" VARCHAR(50) NOT NULL,
    "object_name" VARCHAR(100) NOT NULL,
    "package_name" VARCHAR(100) NOT NULL DEFAULT 'bos.core',
    "version" VARCHAR(50) NOT NULL DEFAULT '1.0.0',
    "caption" VARCHAR(255),
    "sub_type" VARCHAR(50),
    "definition" JSONB NOT NULL DEFAULT '{}',
    "checksum" VARCHAR(64) NOT NULL DEFAULT '',
    "status" VARCHAR(20) NOT NULL DEFAULT 'active',
    "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updated_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "created_by" UUID,
    CONSTRAINT "uq_bos_meta_object" UNIQUE ("object_type", "object_name", "package_name")
);

-- Schema Evolution Migration for _bos_meta_objects
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_meta_objects' AND column_name = 'table_type') THEN
        ALTER TABLE "_bos_meta_objects" RENAME COLUMN "table_type" TO "sub_type";
    END IF;
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_meta_objects' AND column_name = 'definition_ir') THEN
        ALTER TABLE "_bos_meta_objects" RENAME COLUMN "definition_ir" TO "definition";
    END IF;
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_meta_objects' AND column_name = 'data_per_company') THEN
        ALTER TABLE "_bos_meta_objects" DROP COLUMN "data_per_company";
    END IF;
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = '_bos_meta_objects' AND column_name = 'sql_table_name') THEN
        ALTER TABLE "_bos_meta_objects" DROP COLUMN "sql_table_name";
    END IF;
END $$;

-- ADR 12: High-performance GIN index on definition JSONB (Single Source of Truth)
DROP INDEX IF EXISTS "idx_bos_meta_objects_ir";
CREATE INDEX IF NOT EXISTS "idx_bos_meta_objects_def" 
ON "_bos_meta_objects" USING gin ("definition" jsonb_path_ops);

-- 4. Authoritative Database Package Vault (Cryptographic Self-Healing Source of Truth)
CREATE TABLE IF NOT EXISTS "_bos_sys_package_vault" (
    "package_id" VARCHAR(100) NOT NULL,
    "version" VARCHAR(50) NOT NULL,
    "publisher" VARCHAR(200) NOT NULL,
    "merkle_root" CHAR(64) NOT NULL,
    "signature" VARCHAR(256),
    "bundle_bytes" BYTEA NOT NULL,
    "artifacts_json" JSONB NOT NULL DEFAULT '{}',
    "installed_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY ("package_id", "version")
);
CREATE INDEX IF NOT EXISTS "idx_bos_vault_pkg" ON "_bos_sys_package_vault" ("package_id", "installed_at" DESC);

-- ADR 12 Cleanup: Drop deprecated redundant metadata tables
DROP TABLE IF EXISTS "_bos_meta_fields" CASCADE;
DROP TABLE IF EXISTS "_bos_meta_relations" CASCADE;
DROP TABLE IF EXISTS "_bos_meta_state_machines" CASCADE;
"#);

        // 5. Physical Object Mapping Registry (ADR 0003 Multi-Strategy Provisioning)
        sql.push_str(r#"-- 5. Physical Object Mapping Registry
CREATE TABLE IF NOT EXISTS "_bos_object_map" (
    "map_version" INT NOT NULL DEFAULT 1,
    "logical_name" TEXT NOT NULL,
    "tenant_id" UUID,
    "company_id" UUID,
    "layout" VARCHAR(50) NOT NULL DEFAULT 'shared_rls',
    "physical_schema" TEXT NOT NULL DEFAULT 'public',
    "physical_table" TEXT NOT NULL,
    "object_version" VARCHAR(50) NOT NULL DEFAULT '1.0.0',
    PRIMARY KEY ("logical_name", "physical_table")
);
CREATE INDEX IF NOT EXISTS "idx_bos_object_map_lookup" ON "_bos_object_map" ("logical_name", "tenant_id", "company_id");

"#);

        // 7. Multi-Tenant Registry
        sql.push_str(r#"-- 7. Multi-Tenant Registry
CREATE TABLE IF NOT EXISTS "_bos_tenants" (
    "tenant_id" UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    "code" VARCHAR(50) NOT NULL UNIQUE,
    "name" VARCHAR(255) NOT NULL,
    "is_active" BOOLEAN NOT NULL DEFAULT true,
    "settings" JSONB NOT NULL DEFAULT '{}',
    "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

"#);

        // 8. Company Isolation Registry
        sql.push_str(r#"-- 8. Company Isolation Registry
CREATE TABLE IF NOT EXISTS "_bos_companies" (
    "company_id" UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    "tenant_id" UUID REFERENCES "_bos_tenants"("tenant_id") ON DELETE CASCADE,
    "code" VARCHAR(50) NOT NULL,
    "name" VARCHAR(255) NOT NULL,
    "is_active" BOOLEAN NOT NULL DEFAULT true,
    "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Schema Evolution Migration for _bos_companies (allow company-only provisioning without tenant)
DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM information_schema.columns 
        WHERE table_name = '_bos_companies' AND column_name = 'tenant_id' AND is_nullable = 'NO'
    ) THEN
        ALTER TABLE "_bos_companies" ALTER COLUMN "tenant_id" DROP NOT NULL;
    END IF;
END $$;

CREATE UNIQUE INDEX IF NOT EXISTS "uq_bos_tenant_company" ON "_bos_companies" ("tenant_id", "code") WHERE "tenant_id" IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS "uq_bos_company_code_global" ON "_bos_companies" ("code") WHERE "tenant_id" IS NULL;

"#);

        // 9. Privileged Override Statutory Audit Trail
        sql.push_str(r#"-- 9. Privileged Override Statutory Audit Trail
CREATE TABLE IF NOT EXISTS "_system_privileged_audit_log" (
    "id" UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    "table_name" VARCHAR(100) NOT NULL,
    "record_id" VARCHAR(100) NOT NULL,
    "action" VARCHAR(20) NOT NULL,
    "reason" TEXT NOT NULL,
    "ticket_ref" VARCHAR(100) NOT NULL,
    "authorized_by" VARCHAR(100) NOT NULL,
    "old_values" JSONB,
    "new_values" JSONB,
    "actor_id" UUID,
    "timestamp" TIMESTAMPTZ DEFAULT NOW()
);

-- 10. Background Async Job Queue (Scalable Asynchronous Processing)
CREATE TABLE IF NOT EXISTS "_bos_job_queue" (
    "job_id" UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    "tenant_id" UUID,
    "company_id" UUID,
    "user_id" UUID,
    "roles" JSONB NOT NULL DEFAULT '[]'::jsonb,
    "idempotency_key" VARCHAR(255),
    "job_type" VARCHAR(100) NOT NULL,
    "codeunit_name" VARCHAR(100) NOT NULL,
    "method_name" VARCHAR(100) NOT NULL,
    "payload" JSONB NOT NULL DEFAULT '{}',
    "status" VARCHAR(50) NOT NULL DEFAULT 'ready',
    "chunk_size" INT NOT NULL DEFAULT 500,
    "attempts" INT NOT NULL DEFAULT 0,
    "max_attempts" INT NOT NULL DEFAULT 3,
    "error_message" TEXT,
    "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "started_at" TIMESTAMPTZ,
    "completed_at" TIMESTAMPTZ
);
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "tenant_id" UUID;
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "company_id" UUID;
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "user_id" UUID;
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "roles" JSONB DEFAULT '[]'::jsonb;
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "idempotency_key" VARCHAR(255);
ALTER TABLE "_bos_job_queue" ADD COLUMN IF NOT EXISTS "max_attempts" INT NOT NULL DEFAULT 3;
CREATE INDEX IF NOT EXISTS "idx_bos_job_queue_status" ON "_bos_job_queue" ("status", "created_at");
CREATE INDEX IF NOT EXISTS "idx_bos_job_queue_tenant" ON "_bos_job_queue" ("tenant_id");

-- 10a. Single-Use Invite / Password Reset Claim Tokens
CREATE TABLE IF NOT EXISTS "user_claim_token" (
    "_id" UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    "_tenant_id" UUID,
    "_created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "_created_by" UUID,
    "_updated_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "_updated_by" UUID,
    "_system_version" BIGINT NOT NULL DEFAULT 1,
    "token_id" VARCHAR(64) NOT NULL UNIQUE,
    "username" VARCHAR(50) NOT NULL,
    "token_hash" VARCHAR(64) NOT NULL UNIQUE,
    "purpose" VARCHAR(30) NOT NULL,
    "expires_at" TIMESTAMPTZ NOT NULL,
    "consumed" BOOLEAN DEFAULT FALSE,
    "created_by" VARCHAR(50)
);

-- 10b. Shared Passkey Challenge Store (H01 / I03)
CREATE TABLE IF NOT EXISTS "_bos_passkey_challenges" (
    "challenge" VARCHAR(128) PRIMARY KEY,
    "username" VARCHAR(100),
    "expires_at" TIMESTAMPTZ NOT NULL
);
CREATE INDEX IF NOT EXISTS "idx_bos_passkey_challenges_exp" ON "_bos_passkey_challenges" ("expires_at");

-- 10b-2. Registered WebAuthn Passkeys (AUD-02)
CREATE TABLE IF NOT EXISTS "_bos_passkeys" (
    "credential_id" VARCHAR(255) PRIMARY KEY,
    "username" VARCHAR(100) NOT NULL,
    "public_key" TEXT NOT NULL,
    "sign_count" BIGINT NOT NULL DEFAULT 0,
    "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE "_bos_passkeys" ADD COLUMN IF NOT EXISTS "sign_count" BIGINT NOT NULL DEFAULT 0;

-- 10c. Durable Report Job Store (I04 / SCL-04)
CREATE TABLE IF NOT EXISTS "_bos_report_jobs" (
    "id" VARCHAR(64) PRIMARY KEY,
    "tenant_id" UUID,
    "company_id" UUID,
    "user_id" UUID,
    "report_name" VARCHAR(100) NOT NULL,
    "format" VARCHAR(20) NOT NULL,
    "status" VARCHAR(20) NOT NULL,
    "progress" INT NOT NULL DEFAULT 0,
    "error" TEXT,
    "result_bytes" BYTEA,
    "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    "updated_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE "_bos_report_jobs" ADD COLUMN IF NOT EXISTS "user_id" UUID;
CREATE INDEX IF NOT EXISTS "idx_bos_report_jobs_tenant" ON "_bos_report_jobs" ("tenant_id", "status");

-- 10d. Durable Report Template Store (I04 / SCL-04)
CREATE TABLE IF NOT EXISTS "_bos_report_templates" (
    "template_key" VARCHAR(255) PRIMARY KEY,
    "template_bytes" BYTEA NOT NULL,
    "updated_at" TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- 11. Transactional Idempotency Table (DBI-06, fillfactor 70 HOT updates)
CREATE TABLE IF NOT EXISTS "_bos_idempotency" (
    "tenant_id" UUID NOT NULL,
    "idempotency_key" VARCHAR(255) NOT NULL,
    "request_hash" VARCHAR(64) NOT NULL,
    "response_status" INT NOT NULL,
    "response_body" JSONB NOT NULL,
    "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY ("tenant_id", "idempotency_key")
) WITH (fillfactor = 70);
CREATE INDEX IF NOT EXISTS "idx_bos_idempotency_created" ON "_bos_idempotency" ("created_at");

-- 11b. Declarative UI Delta Tree (Base AOT Page Customizations & Personalizations)
CREATE TABLE IF NOT EXISTS "_bos_page_deltas" (
    "_tenant_id" VARCHAR(64) NOT NULL DEFAULT 'DEFAULT',
    "_company_id" VARCHAR(64) NOT NULL DEFAULT 'MAIN',
    "page_name" VARCHAR(128) NOT NULL,
    "user_id" VARCHAR(128) NOT NULL DEFAULT '*',
    "deltas" JSONB NOT NULL DEFAULT '[]'::jsonb,
    "updated_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY ("_tenant_id", "_company_id", "page_name", "user_id")
);

"#);

        // 12. Helper Function: Touch Updated Timestamp & Version
        sql.push_str(r#"-- 12. Helper Function: Touch Updated Timestamp & Version
CREATE OR REPLACE FUNCTION bos_touch_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW."_updated_at" = NOW();
    NEW."_system_version" = COALESCE(OLD."_system_version", 0) + 1;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

"#);

        // 13. Dynamic Multi-Tenant Helpers
        sql.push_str(r#"-- 13. Dynamic Multi-Tenant Topology Helpers
CREATE OR REPLACE FUNCTION bos_create_table_partition(p_table text, p_tenant_id uuid, p_suffix text)
RETURNS void AS $$
BEGIN
    EXECUTE format('CREATE TABLE IF NOT EXISTS %I PARTITION OF %I FOR VALUES IN (%L)',
        p_table || '_tenant_' || p_suffix, p_table, p_tenant_id);
EXCEPTION WHEN duplicate_table THEN
    NULL;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE FUNCTION bos_provision_company_schema(p_schema_name text)
RETURNS void AS $$
BEGIN
    EXECUTE format('CREATE SCHEMA IF NOT EXISTS %I', p_schema_name);
END;
$$ LANGUAGE plpgsql;

"#);

        // 13b. Schema migration journal and relation (foreign key) installer
        sql.push_str("-- 13b. Schema Migration Journal & Relation Installer\n");
        sql.push_str(SCHEMA_SUPPORT_DDL);
        sql.push('\n');
        sql.push_str(SCHEMA_JOURNAL_EXTENSIONS_DDL);
        sql.push('\n');

        sql.push_str("-- 13c. Hash-Chained Audit Log (ADR-0007)\n");
        sql.push_str(AUDIT_LOG_DDL);
        sql.push('\n');

        // 14. System Kernel Status Record
        sql.push_str(&format!(
            r#"-- 14. System Kernel Status Record
INSERT INTO "_bos_sys_info" ("id", "kernel_version", "schema_version", "status", "storage_strategy")
VALUES ('core', '0.1.0', '2026.10', 'active', '{}')
ON CONFLICT ("id") DO UPDATE 
SET "kernel_version" = EXCLUDED."kernel_version",
    "storage_strategy" = EXCLUDED."storage_strategy",
    "last_upgraded_at" = NOW();
"#,
            self.strategy.as_str()
        ));

        sql
    }


}
