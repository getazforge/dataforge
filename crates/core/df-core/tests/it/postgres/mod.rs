//! PostgreSQL. Each test works in a schema of its own or only reads the seed data.

mod actions;
mod compare;
mod completion;
pub(crate) mod copy;
mod ddl_tunnel;
mod design;
mod diagram;
mod dump_trusted;
mod dump_tunnel;
mod export_formats;
mod grid;
mod isolation;
mod lookups;
mod partition_ddl;
mod plan_tree;
mod table_ddl;
mod tunnel_alone;
mod view_ddl;
