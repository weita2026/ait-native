// Named CLI completion facades; raw SDK exports remain independently callable.

fn cli_native_error(py: Python<'_>, error: PyErr) -> String {
    error
        .value(py)
        .str()
        .map(|message| message.to_string_lossy().into_owned())
        .unwrap_or_else(|_| error.to_string())
}

#[pyfunction(name = "cli_init")]
#[pyo3(signature = (repo_root, *, name=None, default_line="main", policy_profile="prototype", default_author_mode="ai_with_human_review", default_model=None, repair_existing=false))]
#[allow(clippy::too_many_arguments)]
fn cli_init_py(
    py: Python<'_>,
    repo_root: &str,
    name: Option<&str>,
    default_line: &str,
    policy_profile: &str,
    default_author_mode: &str,
    default_model: Option<&str>,
    repair_existing: bool,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("init", || {
        initialize_repository_py(
            py,
            repo_root,
            name,
            default_line,
            policy_profile,
            default_author_mode,
            default_model,
            repair_existing,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_git_migrate")]
#[pyo3(signature = (repo_root, staging_root, *, apply=false))]
fn cli_git_migrate_py(
    py: Python<'_>,
    repo_root: &str,
    staging_root: &str,
    apply: bool,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("git.migrate", || {
        git_migrate_operation_py(py, repo_root, staging_root, apply)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_git_recover")]
#[pyo3(signature = (repo_root, *, apply=false))]
fn cli_git_recover_py(py: Python<'_>, repo_root: &str, apply: bool) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("git.recover", || {
        git_recover_operation_py(py, repo_root, apply)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_git_import")]
#[pyo3(signature = (repo_root, source, *, all_branches_and_tags=false, dry_run=false))]
fn cli_git_import_py(
    py: Python<'_>,
    repo_root: &str,
    source: &str,
    all_branches_and_tags: bool,
    dry_run: bool,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("git.import", || {
        git_import_operation_py(py, repo_root, source, all_branches_and_tags, dry_run)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_git_export")]
#[pyo3(signature = (repo_root, target, *, all_lines_and_tags=false, dry_run=false, generation=None, git_object=None))]
fn cli_git_export_py(
    py: Python<'_>,
    repo_root: &str,
    target: &str,
    all_lines_and_tags: bool,
    dry_run: bool,
    generation: Option<&str>,
    git_object: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("git.export", || {
        git_export_operation_py(
            py,
            repo_root,
            target,
            all_lines_and_tags,
            dry_run,
            generation,
            git_object,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_git_restore")]
#[pyo3(signature = (repo_root, generation, git_object, target))]
fn cli_git_restore_py(
    py: Python<'_>,
    repo_root: &str,
    generation: &str,
    git_object: &str,
    target: &str,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("git.restore", || {
        git_restore_operation_py(py, repo_root, generation, git_object, target)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_git_mirror")]
#[pyo3(signature = (repo_root, endpoint, direction, *, dry_run=false))]
fn cli_git_mirror_py(
    py: Python<'_>,
    repo_root: &str,
    endpoint: &str,
    direction: &str,
    dry_run: bool,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("git.mirror", || {
        git_mirror_operation_py(py, repo_root, endpoint, direction, dry_run)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_gc_stats")]
#[pyo3(signature = (repo_root))]
fn cli_gc_stats_py(py: Python<'_>, repo_root: &str) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("gc.stats", || {
        gc_stats_operation_py(py, repo_root)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_gc_validate")]
#[pyo3(signature = (repo_root))]
fn cli_gc_validate_py(py: Python<'_>, repo_root: &str) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("gc.validate", || {
        gc_validate_operation_py(py, repo_root)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_gc_prune")]
#[pyo3(signature = (repo_root, *, apply=false))]
fn cli_gc_prune_py(py: Python<'_>, repo_root: &str, apply: bool) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("gc.prune", || {
        gc_prune_operation_py(py, repo_root, apply)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_binary_db_upgrade_u64_seconds")]
#[pyo3(signature = (repo_root, generation_root, source_time_width, *, activate=false))]
fn cli_binary_db_upgrade_u64_seconds_py(
    py: Python<'_>,
    repo_root: &str,
    generation_root: &str,
    source_time_width: &str,
    activate: bool,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("binary-db.upgrade-u64-seconds", || {
            binary_db_upgrade_u64_seconds_operation_py(
                py,
                repo_root,
                generation_root,
                source_time_width,
                activate,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_binary_db_agent_pool50")]
#[pyo3(signature = (repo_root, generation_root, *, activate=false))]
fn cli_binary_db_agent_pool50_py(
    py: Python<'_>,
    repo_root: &str,
    generation_root: &str,
    activate: bool,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("binary-db.agent-pool50", || {
            binary_db_agent_pool_50_operation_py(py, repo_root, generation_root, activate)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_contract")]
#[pyo3(signature = (
    namespace_root,
    core_repo_root,
    *,
    ext_suffix,
    rustflags="",
    worker_id="shared",
    core_source_fingerprint=None,
    server_source_fingerprint=None
))]
#[expect(
    clippy::too_many_arguments,
    reason = "Python parameters are a compatibility contract"
)]
fn cli_current_source_cache_contract_py(
    py: Python<'_>,
    namespace_root: &str,
    core_repo_root: &str,
    ext_suffix: &str,
    rustflags: &str,
    worker_id: &str,
    core_source_fingerprint: Option<&str>,
    server_source_fingerprint: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("current-source-cache.contract", || {
            current_source_native_cache_contract_py(
                py,
                namespace_root,
                core_repo_root,
                ext_suffix,
                rustflags,
                worker_id,
                core_source_fingerprint,
                server_source_fingerprint,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_mark_building")]
#[pyo3(signature = (namespace_root, core_repo_root, source_mtime_ns, *, ext_suffix, rustflags="", worker_id="shared", core_source_fingerprint=None, server_source_fingerprint=None, extra_json="{}"))]
#[allow(clippy::too_many_arguments)]
fn cli_current_source_cache_mark_building_py(
    py: Python<'_>,
    namespace_root: &str,
    core_repo_root: &str,
    source_mtime_ns: u64,
    ext_suffix: &str,
    rustflags: &str,
    worker_id: &str,
    core_source_fingerprint: Option<&str>,
    server_source_fingerprint: Option<&str>,
    extra_json: &str,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation(
        "current-source-cache.mark-building",
        || {
            current_source_cache_mark_building_operation_py(
                py,
                namespace_root,
                core_repo_root,
                source_mtime_ns,
                ext_suffix,
                rustflags,
                worker_id,
                core_source_fingerprint,
                server_source_fingerprint,
                extra_json,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        },
    );
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_activate")]
#[pyo3(signature = (namespace_root, core_repo_root, source_mtime_ns, *, ext_suffix, rustflags="", worker_id="shared", core_source_fingerprint=None, server_source_fingerprint=None, extra_json="{}", register_lease=false, owner_pid=None))]
#[allow(clippy::too_many_arguments)]
fn cli_current_source_cache_activate_py(
    py: Python<'_>,
    namespace_root: &str,
    core_repo_root: &str,
    source_mtime_ns: u64,
    ext_suffix: &str,
    rustflags: &str,
    worker_id: &str,
    core_source_fingerprint: Option<&str>,
    server_source_fingerprint: Option<&str>,
    extra_json: &str,
    register_lease: bool,
    owner_pid: Option<u32>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("current-source-cache.activate", || {
            current_source_cache_activate_operation_py(
                py,
                namespace_root,
                core_repo_root,
                source_mtime_ns,
                ext_suffix,
                rustflags,
                worker_id,
                core_source_fingerprint,
                server_source_fingerprint,
                extra_json,
                register_lease,
                owner_pid,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_release_lease")]
#[pyo3(signature = (lease_path, namespace_root, *, remove_unleased_ready=false))]
fn cli_current_source_cache_release_lease_py(
    py: Python<'_>,
    lease_path: &str,
    namespace_root: &str,
    remove_unleased_ready: bool,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation(
        "current-source-cache.release-lease",
        || {
            current_source_cache_release_lease_operation_py(
                py,
                lease_path,
                namespace_root,
                remove_unleased_ready,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        },
    );
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_prune")]
#[pyo3(signature = (namespace_root, *, now=None, idle_ttl_seconds=None, build_stale_seconds=None, max_bytes=None, remove_unleased_ready=false))]
fn cli_current_source_cache_prune_py(
    py: Python<'_>,
    namespace_root: &str,
    now: Option<f64>,
    idle_ttl_seconds: Option<u64>,
    build_stale_seconds: Option<u64>,
    max_bytes: Option<u64>,
    remove_unleased_ready: bool,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("current-source-cache.prune", || {
            current_source_cache_prune_operation_py(
                py,
                namespace_root,
                now,
                idle_ttl_seconds,
                build_stale_seconds,
                max_bytes,
                remove_unleased_ready,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_seed_canonical")]
#[pyo3(signature = (namespace_root, core_repo_root, repo_root, canonical_repo_root, core_source_mtime_ns, *, ext_suffix, rustflags="", worker_id="shared", core_source_fingerprint=None, server_source_fingerprint=None))]
#[allow(clippy::too_many_arguments)]
fn cli_current_source_cache_seed_canonical_py(
    py: Python<'_>,
    namespace_root: &str,
    core_repo_root: &str,
    repo_root: &str,
    canonical_repo_root: &str,
    core_source_mtime_ns: u64,
    ext_suffix: &str,
    rustflags: &str,
    worker_id: &str,
    core_source_fingerprint: Option<&str>,
    server_source_fingerprint: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation(
        "current-source-cache.seed-canonical",
        || {
            current_source_cache_seed_canonical_operation_py(
                py,
                namespace_root,
                core_repo_root,
                repo_root,
                canonical_repo_root,
                core_source_mtime_ns,
                ext_suffix,
                rustflags,
                worker_id,
                core_source_fingerprint,
                server_source_fingerprint,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        },
    );
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_extension_fresh")]

fn cli_current_source_cache_extension_fresh_py(
    py: Python<'_>,
    metadata_path: &str,
    extension_path: &str,
    source_mtime_ns: u64,
    source_fingerprint: &str,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation(
        "current-source-cache.extension-fresh",
        || {
            current_source_cache_extension_fresh_operation_py(
                py,
                metadata_path,
                extension_path,
                source_mtime_ns,
                source_fingerprint,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        },
    );
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_binary_fresh")]
#[allow(clippy::too_many_arguments)]
fn cli_current_source_cache_binary_fresh_py(
    py: Python<'_>,
    metadata_path: &str,
    binary_path: &str,
    metadata_fingerprint_key: &str,
    metadata_source_mtime_key: &str,
    metadata_mtime_key: &str,
    metadata_sha_key: &str,
    source_mtime_ns: u64,
    source_fingerprint: &str,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation(
        "current-source-cache.binary-fresh",
        || {
            current_source_cache_binary_fresh_operation_py(
                py,
                metadata_path,
                binary_path,
                metadata_fingerprint_key,
                metadata_source_mtime_key,
                metadata_mtime_key,
                metadata_sha_key,
                source_mtime_ns,
                source_fingerprint,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        },
    );
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_core_fingerprint")]

fn cli_current_source_cache_core_fingerprint_py(
    py: Python<'_>,
    repo_root: &str,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation(
        "current-source-cache.core-fingerprint",
        || {
            current_source_cache_core_fingerprint_operation_py(py, repo_root)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        },
    );
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_server_fingerprint")]

fn cli_current_source_cache_server_fingerprint_py(
    py: Python<'_>,
    repo_root: &str,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation(
        "current-source-cache.server-fingerprint",
        || {
            current_source_cache_server_fingerprint_operation_py(py, repo_root)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        },
    );
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_core_mtime")]

fn cli_current_source_cache_core_mtime_py(py: Python<'_>, repo_root: &str) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("current-source-cache.core-mtime", || {
            current_source_cache_core_mtime_operation_py(py, repo_root)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_current_source_cache_server_mtime")]

fn cli_current_source_cache_server_mtime_py(
    py: Python<'_>,
    repo_root: &str,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation(
        "current-source-cache.server-mtime",
        || {
            current_source_cache_server_mtime_operation_py(py, repo_root)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        },
    );
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_adapter_check")]
#[pyo3(signature = (repo_root, version, *, line_name="main", target=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_adapter_check_py(
    py: Python<'_>,
    repo_root: &str,
    version: &str,
    line_name: &str,
    target: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("release.adapter.check", || {
            release_adapter_check_operation_py(py, repo_root, version, line_name, target)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_adapter_build")]
#[pyo3(signature = (repo_root, version, *, line_name="main", target=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_adapter_build_py(
    py: Python<'_>,
    repo_root: &str,
    version: &str,
    line_name: &str,
    target: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("release.adapter.build", || {
            release_adapter_build_operation_py(py, repo_root, version, line_name, target)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_candidate_create")]
#[pyo3(signature = (repo_root, version, *, line_name="main", profile=None, channel=None, public_source_root=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_candidate_create_py(
    py: Python<'_>,
    repo_root: &str,
    version: &str,
    line_name: &str,
    profile: Option<&str>,
    channel: Option<&str>,
    public_source_root: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("release.candidate.create", || {
            release_candidate_create_operation_py(
                py,
                repo_root,
                version,
                line_name,
                profile,
                channel,
                public_source_root,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_check")]
#[pyo3(signature = (repo_root, release_id, *, receipts=None, public_source_root=None, tests_command=None, skip_tests_reason=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_check_py(
    py: Python<'_>,
    repo_root: &str,
    release_id: &str,
    receipts: Option<&str>,
    public_source_root: Option<&str>,
    tests_command: Option<&str>,
    skip_tests_reason: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("release.check", || {
        release_check_operation_py(
            py,
            repo_root,
            release_id,
            receipts,
            public_source_root,
            tests_command,
            skip_tests_reason,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_build")]
#[pyo3(signature = (repo_root, release_id, *, receipts=None, public_source_root=None, native_matrix_dir=None, native_command_dir=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_build_py(
    py: Python<'_>,
    repo_root: &str,
    release_id: &str,
    receipts: Option<&str>,
    public_source_root: Option<&str>,
    native_matrix_dir: Option<&str>,
    native_command_dir: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("release.build", || {
        release_build_operation_py(
            py,
            repo_root,
            release_id,
            receipts,
            public_source_root,
            native_matrix_dir,
            native_command_dir,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_native_source")]
#[pyo3(signature = (repo_root, release_id, *, target, source_dir, runner, runner_image, rust_toolchain, rustc_path))]
#[allow(clippy::too_many_arguments)]
fn cli_release_native_source_py(
    py: Python<'_>,
    repo_root: &str,
    release_id: &str,
    target: &str,
    source_dir: &str,
    runner: &str,
    runner_image: &str,
    rust_toolchain: &str,
    rustc_path: &str,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("release.native-source", || {
            release_native_source_operation_py(
                py,
                repo_root,
                release_id,
                target,
                source_dir,
                runner,
                runner_image,
                rust_toolchain,
                rustc_path,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_native_bundle")]
#[pyo3(signature = (repo_root, release_id, native_matrix_dir))]
#[allow(clippy::too_many_arguments)]
fn cli_release_native_bundle_py(
    py: Python<'_>,
    repo_root: &str,
    release_id: &str,
    native_matrix_dir: &str,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("release.native-bundle", || {
            release_native_bundle_operation_py(py, repo_root, release_id, native_matrix_dir)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_package")]
#[pyo3(signature = (repo_root, release_id, channel, *, public_source_root=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_package_py(
    py: Python<'_>,
    repo_root: &str,
    release_id: &str,
    channel: &str,
    public_source_root: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("release.package", || {
        release_package_operation_py(py, repo_root, release_id, channel, public_source_root)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_promote")]
#[pyo3(signature = (repo_root, release_id, channel, *, public_source_root=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_promote_py(
    py: Python<'_>,
    repo_root: &str,
    release_id: &str,
    channel: &str,
    public_source_root: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("release.promote", || {
        release_promote_operation_py(py, repo_root, release_id, channel, public_source_root)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_formula")]
#[pyo3(signature = (repo_root, release_id, name, *, python_formula=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_formula_py(
    py: Python<'_>,
    repo_root: &str,
    release_id: &str,
    name: &str,
    python_formula: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("release.formula", || {
        release_formula_operation_py(py, repo_root, release_id, name, python_formula)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_show")]
#[pyo3(signature = (repo_root, release_id, *, remote_name=None, public_source_root=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_show_py(
    py: Python<'_>,
    repo_root: &str,
    release_id: &str,
    remote_name: Option<&str>,
    public_source_root: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("release.show", || {
        release_show_operation_py(py, repo_root, release_id, remote_name, public_source_root)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_release_publish")]
#[pyo3(signature = (repo_root, release_id, *, remote_name=None))]
#[allow(clippy::too_many_arguments)]
fn cli_release_publish_py(
    py: Python<'_>,
    repo_root: &str,
    release_id: &str,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("release.publish", || {
        release_publish_operation_py(py, repo_root, release_id, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_config_show")]

fn cli_config_show_py(py: Python<'_>, repo_root: &str) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("config.show", || {
        task_workflow_config_show_py(py, repo_root)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_config_set")]

fn cli_config_set_py(
    py: Python<'_>,
    repo_root: &str,
    payload: Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("config.set", || {
        configure_repository_py(py, repo_root, payload)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_config_unset")]

fn cli_config_unset_py(py: Python<'_>, repo_root: &str, key: &str) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("config.unset", || {
        unset_configuration_py(py, repo_root, key)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_remote_add")]
#[pyo3(signature = (repo_root, *, payload))]
fn cli_remote_add_py(
    py: Python<'_>,
    repo_root: &str,
    payload: Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("remote.add", || {
        task_workflow_remote_add_py(py, repo_root, payload)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_remote_list")]

fn cli_remote_list_py(py: Python<'_>, repo_root: &str) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("remote.list", || {
        task_workflow_remote_list_py(py, repo_root)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_remote_recover_head")]
#[pyo3(signature = (repo_root, *, remote_name=None, jobs=8, apply=false))]
fn cli_remote_recover_head_py(
    py: Python<'_>,
    repo_root: &str,
    remote_name: Option<&str>,
    jobs: usize,
    apply: bool,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("remote.recover-head", || {
            remote_recover_head_operation_py(py, repo_root, remote_name, jobs, apply)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_external_doctor")]
#[pyo3(signature = (repo_root, *, fail_on_blocking=false))]
#[allow(clippy::too_many_arguments)]
fn cli_external_doctor_py(
    py: Python<'_>,
    repo_root: &str,
    fail_on_blocking: bool,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("external.doctor", || {
        external_doctor_operation_py(py, repo_root, fail_on_blocking)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_external_link")]
#[pyo3(signature = (repo_root, name, path))]
#[allow(clippy::too_many_arguments)]
fn cli_external_link_py(
    py: Python<'_>,
    repo_root: &str,
    name: &str,
    path: &str,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("external.link", || {
        external_link_operation_py(py, repo_root, name, path)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_team_contacts")]
#[pyo3(signature = (repo_root))]
fn cli_team_contacts_py(py: Python<'_>, repo_root: &str) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("team.contacts", || {
        team_contacts_operation_py(py, repo_root)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_team_session_ensure")]
#[pyo3(signature = (repo_root, agent, *, role=None))]
fn cli_team_session_ensure_py(
    py: Python<'_>,
    repo_root: &str,
    agent: u32,
    role: Option<u32>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("team.session.ensure", || {
            team_session_ensure_operation_py(py, repo_root, agent, role)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_team_session_acknowledge")]
#[pyo3(signature = (repo_root, activation))]
fn cli_team_session_acknowledge_py(
    py: Python<'_>,
    repo_root: &str,
    activation: &str,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("team.session.acknowledge", || {
            team_session_acknowledge_operation_py(py, repo_root, activation)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_repo_show")]
#[pyo3(signature = (repo_root, *, remote_name=None))]
fn cli_repo_show_py(
    py: Python<'_>,
    repo_root: &str,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("repo.show", || {
        repository_show_operation_py(py, repo_root, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_repo_ci_capabilities")]
#[pyo3(signature = (repo_root, *, remote_name=None))]
fn cli_repo_ci_capabilities_py(
    py: Python<'_>,
    repo_root: &str,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("repo.ci-capabilities", || {
            repository_ci_capabilities_operation_py(py, repo_root, remote_name)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_repo_retire")]
#[pyo3(signature = (repo_root, *, remote_name=None, abort=false))]
fn cli_repo_retire_py(
    py: Python<'_>,
    repo_root: &str,
    remote_name: Option<String>,
    abort: bool,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("repo.retire", || {
        repository_retire_operation_py(py, repo_root, remote_name, abort)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_repo_restore")]
#[pyo3(signature = (repo_root, *, remote_name=None))]
fn cli_repo_restore_py(
    py: Python<'_>,
    repo_root: &str,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("repo.restore", || {
        repository_restore_operation_py(py, repo_root, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_repo_jobs")]
#[pyo3(signature = (repo_root, *, remote_name=None, worker_job_index=None, state=None, limit=None))]
fn cli_repo_jobs_py(
    py: Python<'_>,
    repo_root: &str,
    remote_name: Option<String>,
    worker_job_index: Option<u32>,
    state: Option<String>,
    limit: Option<u32>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("repo.jobs", || {
        repository_jobs_operation_py(py, repo_root, remote_name, worker_job_index, state, limit)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_auth_whoami")]
#[pyo3(signature = (repo_root, *, remote_name=None, repo_name=None))]
fn cli_auth_whoami_py(
    py: Python<'_>,
    repo_root: &str,
    remote_name: Option<String>,
    repo_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("auth.whoami", || {
        task_workflow_auth_whoami_py(py, repo_root, remote_name, repo_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_auth_bindings")]
#[pyo3(signature = (repo_root, *, remote_name=None, repo_name=None))]
fn cli_auth_bindings_py(
    py: Python<'_>,
    repo_root: &str,
    remote_name: Option<String>,
    repo_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("auth.bindings", || {
        task_workflow_auth_bindings_py(py, repo_root, remote_name, repo_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_auth_grant")]
#[pyo3(signature = (repo_root, *, actor_identity, roles, remote_name=None, repo_name=None))]
fn cli_auth_grant_py(
    py: Python<'_>,
    repo_root: &str,
    actor_identity: String,
    roles: Vec<String>,
    remote_name: Option<String>,
    repo_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("auth.grant", || {
        task_workflow_auth_grant_py(py, repo_root, actor_identity, roles, remote_name, repo_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_doctor_memory_root")]

fn cli_doctor_memory_root_py(py: Python<'_>, repo_root: &str) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("doctor.memory-root", || {
        doctor_memory_root_operation_py(py, repo_root)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_doctor_runtime_root")]

fn cli_doctor_runtime_root_py(py: Python<'_>, repo_root: &str) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("doctor.runtime-root", || {
            task_workflow_doctor_runtime_root_py(py, repo_root)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_doctor_plan_authority")]

fn cli_doctor_plan_authority_py(py: Python<'_>, repo_root: &str) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("doctor.plan-authority", || {
            doctor_plan_authority_operation_py(py, repo_root)
                .map(|_| ())
                .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_plan_list")]
#[pyo3(signature = (repo_root, *, local=false, remote_name=None))]
fn cli_plan_list_py(
    py: Python<'_>,
    repo_root: &str,
    local: bool,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("plan.list", || {
        plan_list_operation_py(py, repo_root, local, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_plan_revisions")]
#[pyo3(signature = (repo_root, plan_id, *, local=false, remote_name=None))]
fn cli_plan_revisions_py(
    py: Python<'_>,
    repo_root: &str,
    plan_id: &str,
    local: bool,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("plan.revisions", || {
        plan_revisions_operation_py(py, repo_root, plan_id, local, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_plan_candidates")]
#[pyo3(signature = (repo_root, *, include_all=false, contains=None, local=false, remote_name=None))]
fn cli_plan_candidates_py(
    py: Python<'_>,
    repo_root: &str,
    include_all: bool,
    contains: Option<&str>,
    local: bool,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("plan.candidates", || {
        plan_candidates_operation_py(py, repo_root, include_all, contains, local, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_plan_sync")]
#[pyo3(signature = (repo_root, target, *, plan_ref=None, prune=false, local=false, remote_name=None, reconcile=false))]
#[allow(clippy::too_many_arguments)]
fn cli_plan_sync_py(
    py: Python<'_>,
    repo_root: &str,
    target: &str,
    plan_ref: Option<&str>,
    prune: bool,
    local: bool,
    remote_name: Option<&str>,
    reconcile: bool,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("plan.sync", || {
        plan_sync_operation_py(
            py,
            repo_root,
            target,
            plan_ref,
            prune,
            local,
            remote_name,
            reconcile,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_workflow_reconcile")]
#[pyo3(signature = (repo_root, *, remote_name=None, task_id=None, apply=false, safe_only=false, scheduled=false, limit=100))]
#[allow(clippy::too_many_arguments)]
fn cli_workflow_reconcile_py(
    py: Python<'_>,
    repo_root: &str,
    remote_name: Option<&str>,
    task_id: Option<&str>,
    apply: bool,
    safe_only: bool,
    scheduled: bool,
    limit: usize,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("workflow.reconcile", || {
        workflow_reconcile_operation_py(
            py,
            repo_root,
            remote_name,
            task_id,
            apply,
            safe_only,
            scheduled,
            limit,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_workflow_guide")]
#[pyo3(signature = (repo_root, topic=None))]
fn cli_workflow_guide_py(py: Python<'_>, repo_root: &str, topic: Option<&str>) -> PyResult<Py<PyAny>> {
    let completion = py.detach(|| ait_cli::cli_result::cli_workflow_guide(repo_root, topic));
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_show")]
#[pyo3(signature = (repo_root, reference, *, remote_name=None))]
fn cli_review_show_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("review.show", || {
        review_show_operation_py(py, repo_root, reference, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_team_request")]
#[pyo3(signature = (repo_root, reference, reviewer_groups, *, patchset_id=None, note=None, remote_name=None))]
fn cli_review_team_request_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    reviewer_groups: Vec<String>,
    patchset_id: Option<String>,
    note: Option<String>,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("review.team.request", || {
            review_team_request_operation_py(
                py,
                repo_root,
                reference,
                reviewer_groups,
                patchset_id,
                note,
                remote_name,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_team_approve")]
#[pyo3(signature = (repo_root, reference, *, patchset_id=None, reviewer=None, message=None, remote_name=None))]
fn cli_review_team_approve_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    patchset_id: Option<String>,
    reviewer: Option<String>,
    message: Option<String>,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("review.team.approve", || {
            review_team_approve_operation_py(
                py,
                repo_root,
                reference,
                patchset_id,
                reviewer,
                message,
                remote_name,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_team_request_changes")]
#[pyo3(signature = (repo_root, reference, *, patchset_id=None, reviewer=None, message=None, remote_name=None))]
fn cli_review_team_request_changes_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    patchset_id: Option<String>,
    reviewer: Option<String>,
    message: Option<String>,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("review.team.request-changes", || {
            review_team_request_changes_operation_py(
                py,
                repo_root,
                reference,
                patchset_id,
                reviewer,
                message,
                remote_name,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_team_comment")]
#[pyo3(signature = (repo_root, reference, *, patchset_id=None, reviewer=None, message=None, remote_name=None))]
fn cli_review_team_comment_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    patchset_id: Option<String>,
    reviewer: Option<String>,
    message: Option<String>,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("review.team.comment", || {
            review_team_comment_operation_py(
                py,
                repo_root,
                reference,
                patchset_id,
                reviewer,
                message,
                remote_name,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_team_defer")]
#[pyo3(signature = (repo_root, reference, *, patchset_id=None, reviewer=None, message=None, remote_name=None))]
fn cli_review_team_defer_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    patchset_id: Option<String>,
    reviewer: Option<String>,
    message: Option<String>,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("review.team.defer", || {
        review_team_defer_operation_py(
            py,
            repo_root,
            reference,
            patchset_id,
            reviewer,
            message,
            remote_name,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_task_approve")]
#[pyo3(signature = (repo_root, reference, patchset_id, message, *, remote_name=None))]
fn cli_review_task_approve_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    patchset_id: &str,
    message: &str,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("review.task.approve", || {
            review_task_approve_operation_py(
                py,
                repo_root,
                reference,
                patchset_id,
                message,
                remote_name,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_task_request_changes")]
#[pyo3(signature = (repo_root, reference, *, patchset_id=None, message=None, remote_name=None))]
fn cli_review_task_request_changes_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    patchset_id: Option<String>,
    message: Option<String>,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("review.task.request-changes", || {
            review_task_request_changes_operation_py(
                py,
                repo_root,
                reference,
                patchset_id,
                message,
                remote_name,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_task_comment")]
#[pyo3(signature = (repo_root, reference, *, patchset_id=None, message=None, remote_name=None))]
fn cli_review_task_comment_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    patchset_id: Option<String>,
    message: Option<String>,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion =
        ait_cli::cli_result::complete_recorded_operation("review.task.comment", || {
            review_task_comment_operation_py(
                py,
                repo_root,
                reference,
                patchset_id,
                message,
                remote_name,
            )
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
        });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_task_defer")]
#[pyo3(signature = (repo_root, reference, *, patchset_id=None, message=None, remote_name=None))]
fn cli_review_task_defer_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    patchset_id: Option<String>,
    message: Option<String>,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("review.task.defer", || {
        review_task_defer_operation_py(py, repo_root, reference, patchset_id, message, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_code_submit")]
#[pyo3(signature = (repo_root, reference, patchset_id, message, *, reviewer=None, remote_name=None))]
fn cli_review_code_submit_py(
    py: Python<'_>,
    repo_root: &str,
    reference: &str,
    patchset_id: &str,
    message: &str,
    reviewer: Option<String>,
    remote_name: Option<String>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("review.code.submit", || {
        review_code_submit_operation_py(
            py,
            repo_root,
            reference,
            patchset_id,
            message,
            reviewer,
            remote_name,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_review_code_template")]
#[pyo3(signature = (repo_root, *, style=None))]
fn cli_review_code_template_py(
    py: Python<'_>,
    repo_root: &str,
    style: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = py.detach(|| ait_cli::cli_result::cli_review_code_template(repo_root, style));
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_attest_put")]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (
    repo_root,
    *,
    patchset_id=None,
    change_id=None,
    tests=None,
    lint=None,
    security=None,
    license=None,
    author_mode=None,
    model=None,
    remote_name=None,
    repo_name=None
))]
fn cli_attest_put_py(
    py: Python<'_>,
    repo_root: &str,
    patchset_id: Option<&str>,
    change_id: Option<&str>,
    tests: Option<&str>,
    lint: Option<&str>,
    security: Option<&str>,
    license: Option<&str>,
    author_mode: Option<&str>,
    model: Option<&str>,
    remote_name: Option<&str>,
    repo_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("attest.put", || {
        task_workflow_attest_put_py(
            py,
            repo_root,
            patchset_id,
            change_id,
            tests,
            lint,
            security,
            license,
            author_mode,
            model,
            remote_name,
            repo_name,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_attest_show")]
#[pyo3(signature = (repo_root, patchset_id, *, remote_name=None))]
fn cli_attest_show_py(
    py: Python<'_>,
    repo_root: &str,
    patchset_id: &str,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("attest.show", || {
        task_workflow_attest_show_py(py, repo_root, patchset_id, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_policy_eval")]
#[pyo3(signature = (repo_root, patchset_id, *, remote_name=None, repo_name=None))]
fn cli_policy_eval_py(
    py: Python<'_>,
    repo_root: &str,
    patchset_id: &str,
    remote_name: Option<&str>,
    repo_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("policy.eval", || {
        task_workflow_policy_eval_py(py, repo_root, patchset_id, remote_name, repo_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_policy_show")]
#[pyo3(signature = (repo_root, patchset_id, *, remote_name=None, repo_name=None))]
fn cli_policy_show_py(
    py: Python<'_>,
    repo_root: &str,
    patchset_id: &str,
    remote_name: Option<&str>,
    repo_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("policy.show", || {
        task_workflow_policy_show_py(py, repo_root, patchset_id, remote_name, repo_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_policy_waive")]
#[pyo3(signature = (repo_root, patchset_id, *, rule_name, reason, expires_at=None, remote_name=None, repo_name=None))]
#[expect(
    clippy::too_many_arguments,
    reason = "Python parameters are a compatibility contract"
)]
fn cli_policy_waive_py(
    py: Python<'_>,
    repo_root: &str,
    patchset_id: &str,
    rule_name: &str,
    reason: &str,
    expires_at: Option<&str>,
    remote_name: Option<&str>,
    repo_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("policy.waive", || {
        task_workflow_policy_waive_py(
            py,
            repo_root,
            patchset_id,
            rule_name,
            reason,
            expires_at,
            remote_name,
            repo_name,
        )
        .map(|_| ())
        .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_plan_show")]
#[pyo3(signature = (repo_root, plan_id, *, revision=None, local=false, remote_name=None))]
fn cli_plan_show_py(
    py: Python<'_>,
    repo_root: &str,
    plan_id: &str,
    revision: Option<&str>,
    local: bool,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("plan.show", || {
        plan_show_operation_py(py, repo_root, plan_id, revision, local, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_plan_items")]
#[pyo3(signature = (repo_root, plan_id, *, revision=None, local=false, remote_name=None))]
fn cli_plan_items_py(
    py: Python<'_>,
    repo_root: &str,
    plan_id: &str,
    revision: Option<&str>,
    local: bool,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("plan.items", || {
        plan_items_operation_py(py, repo_root, plan_id, revision, local, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

#[pyfunction(name = "cli_plan_inspect")]
#[pyo3(signature = (repo_root, plan_id, *, revision=None, local=false, remote_name=None))]
fn cli_plan_inspect_py(
    py: Python<'_>,
    repo_root: &str,
    plan_id: &str,
    revision: Option<&str>,
    local: bool,
    remote_name: Option<&str>,
) -> PyResult<Py<PyAny>> {
    let completion = ait_cli::cli_result::complete_recorded_operation("plan.inspect", || {
        plan_inspect_operation_py(py, repo_root, plan_id, revision, local, remote_name)
            .map(|_| ())
            .map_err(|error| cli_native_error(py, error))
    });
    render_json_value(py, completion.to_value())
}

fn register_cli_completions(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(cli_help_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_version_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_usage_error_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_plan_show_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_plan_items_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_plan_inspect_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_init_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_git_migrate_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_git_recover_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_git_import_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_git_export_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_git_restore_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_git_mirror_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_gc_stats_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_gc_validate_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_gc_prune_py, module)?)?;
    module.add_function(wrap_pyfunction!(
        cli_binary_db_upgrade_u64_seconds_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(cli_binary_db_agent_pool50_py, module)?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_contract_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_mark_building_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_activate_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_release_lease_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(cli_current_source_cache_prune_py, module)?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_seed_canonical_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_extension_fresh_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_binary_fresh_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_core_fingerprint_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_server_fingerprint_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_core_mtime_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(
        cli_current_source_cache_server_mtime_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(cli_release_adapter_check_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_adapter_build_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_candidate_create_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_check_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_build_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_native_source_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_native_bundle_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_package_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_promote_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_formula_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_show_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_release_publish_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_config_show_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_config_set_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_config_unset_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_remote_add_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_remote_list_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_remote_recover_head_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_external_doctor_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_external_link_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_team_contacts_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_team_session_ensure_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_team_session_acknowledge_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_repo_show_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_repo_ci_capabilities_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_repo_retire_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_repo_restore_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_repo_jobs_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_auth_whoami_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_auth_bindings_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_auth_grant_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_doctor_memory_root_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_doctor_runtime_root_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_doctor_plan_authority_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_plan_list_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_plan_revisions_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_plan_candidates_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_plan_sync_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_workflow_reconcile_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_workflow_guide_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_review_show_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_review_team_request_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_review_team_approve_py, module)?)?;
    module.add_function(wrap_pyfunction!(
        cli_review_team_request_changes_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(cli_review_team_comment_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_review_team_defer_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_review_task_approve_py, module)?)?;
    module.add_function(wrap_pyfunction!(
        cli_review_task_request_changes_py,
        module
    )?)?;
    module.add_function(wrap_pyfunction!(cli_review_task_comment_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_review_task_defer_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_review_code_submit_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_review_code_template_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_attest_put_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_attest_show_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_policy_eval_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_policy_show_py, module)?)?;
    module.add_function(wrap_pyfunction!(cli_policy_waive_py, module)?)?;
    Ok(())
}

#[pyfunction(name = "cli_help")]
fn cli_help_py(py: Python<'_>, command_path: Vec<String>) -> PyResult<Py<PyAny>> {
    render_json_value(py, ait_cli::cli_result::cli_help(&command_path).to_value())
}

#[pyfunction(name = "cli_version")]
fn cli_version_py(py: Python<'_>) -> PyResult<Py<PyAny>> {
    render_json_value(py, ait_cli::cli_result::cli_version().to_value())
}

#[pyfunction(name = "cli_usage_error")]
fn cli_usage_error_py(py: Python<'_>, failure: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let completion = match parse_json_value(failure, "CLI usage failure").and_then(|value| {
        ait_cli::cli_result::CliUsageFailure::from_json(&value).map_err(PyValueError::new_err)
    }) {
        Ok(failure) => ait_cli::cli_result::cli_usage_error(failure),
        Err(error) => {
            let mut completion = ait_cli::cli_result::CliCompletion::failure(
                None,
                "USAGE_ERROR",
                cli_native_error(py, error),
                2,
            );
            completion.result["data"]["operation_started"] = ait_core::json_support::json!(false);
            completion
        }
    };
    render_json_value(py, completion.to_value())
}
