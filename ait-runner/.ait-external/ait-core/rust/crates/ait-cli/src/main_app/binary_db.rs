fn run_binary_db_command(command: BinaryDbCommand) -> Result<(), String> {
    use crate::binding_binary_db as service;
    let payload = match command {
        BinaryDbCommand::AgentPool50(args) => service::convert_agent_pool_50(
            args.repo_root,
            args.generation_root,
            args.activate,
        ),
        BinaryDbCommand::UpgradeU64Seconds(args) => service::upgrade_u64_seconds(
            args.repo_root,
            args.generation_root,
            args.source_time_width,
            args.activate,
        ),
    }?;
    print_json(&payload)
}
