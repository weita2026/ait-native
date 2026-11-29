fn run_tag(repo: RepoRuntime, command: TagCommand) -> Result<(), String> {
    match command {
        TagCommand::Create(args) => {
            let payload = tag_create_cmd(
                &repo,
                TagCreateRequest {
                    name: args.name,
                    snapshot_id: args.snapshot,
                    message: args.message,
                },
            )?;
            {
                print_json(&payload)
            }
        }
        TagCommand::List(_) => {
            let payload = tag_list_cmd(&repo)?;
            {
                print_json(&payload)
            }
        }
        TagCommand::Show(args) => {
            let payload = tag_show_cmd(&repo, &args.name)?;
            {
                print_json(&payload)
            }
        }
        TagCommand::Delete(args) => {
            let payload = tag_delete_cmd(&repo, &args.name)?;
            {
                print_json(&payload)
            }
        }
    }
}
