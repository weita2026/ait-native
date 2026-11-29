"""Python terminal parsing for the named, in-process Rust domain APIs."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
from functools import partial
from pathlib import Path
import sys
from typing import Any, NoReturn, Sequence, TextIO

from ._cli_control import (
    MetadataUnavailable, REMOVED_OPTIONS, RESULT_CONTRACT, binding_error, encode, metadata, metadata_error,
    usage_result,
)
from ._cli_results import read_result_data
from .errors import NativeBridgeError, NativeProtocolError
from .runtime import NativeRuntime


@dataclass(frozen=True)
class _UsageFailure(Exception):
    path: tuple[str, ...]
    kind: str
    message: str
    argument: str | None = None


@dataclass(frozen=True)
class _ControlRequest(Exception):
    name: str
    path: tuple[str, ...] = ()


class _ShowVersion(argparse.Action):
    def __init__(self, option_strings: Sequence[str], dest: str, **kwargs: Any) -> None:
        super().__init__(option_strings, dest, nargs=0, **kwargs)

    def __call__(self, *args: Any, **kwargs: Any) -> NoReturn:
        raise _ControlRequest("version")


class _StoreOnce(argparse.Action):
    """Preserve native errors for repeated singleton options."""

    def __call__(self, parser: argparse.ArgumentParser, namespace: argparse.Namespace,
                 values: Any, option_string: str | None = None) -> None:
        if self.option_strings:
            seen = getattr(namespace, "_ait_seen_options", set())
            if self.dest in seen:
                parser.error(f"argument {self.option_strings[0]} cannot be used multiple times")
            seen.add(self.dest)
            namespace._ait_seen_options = seen
        setattr(namespace, self.dest, self.const if self.nargs == 0 else values)


class _ArgumentParser(argparse.ArgumentParser):
    """Parse singleton options and selected intermixed path grammars."""

    def __init__(self, *args: Any, intermixed: bool = False, **kwargs: Any) -> None:
        super().__init__(*args, **kwargs)
        self.register("action", None, _StoreOnce)
        self.register("action", "store", _StoreOnce)
        self.register("action", "store_true", partial(_StoreOnce, nargs=0, const=True, default=False))
        self.register("action", "store_false", partial(_StoreOnce, nargs=0, const=False, default=True))
        self._intermixed = intermixed
        self._parsing_intermixed = False
        self._parsing_control_prefix = False
        self._help_commands: dict[str, _ArgumentParser] = {}
        self._capture_parser: _ArgumentParser | None = None
        self._help_target: _ArgumentParser | None = None

    def add_subparsers(self, **kwargs: Any) -> Any:
        commands = super().add_subparsers(**kwargs)
        self._help_commands = commands.choices
        help_command = commands.add_parser(
            "help", add_help=False,
            help="Print this message or the help of the given subcommand(s)",
            description="Print this message or the help of the given subcommand(s)",
        )
        help_command.add_argument("command", nargs="*", metavar="COMMAND",
                                  help="Print help for the subcommand(s)")
        return commands

    @property
    def command_path(self) -> tuple[str, ...]:
        return tuple(self.prog.split()[1:])

    def error(self, message: str) -> NoReturn:
        if message.startswith("unrecognized arguments:"):
            tokens = message.partition(":")[2].split()
            argument = tokens[0].partition("=")[0] if tokens and tokens[0].startswith("-") else None
            raise _UsageFailure(self.command_path, "unknown_option", "Unrecognized argument.", argument)
        if message.startswith("the following arguments are required:"):
            raise _UsageFailure(self.command_path, "missing_argument", message)
        if "invalid choice:" in message and message.startswith("argument command:"):
            raise _UsageFailure(self.command_path, "unknown_command", "Unrecognized command. Use --help for available commands.")
        if "not allowed with argument" in message or "cannot be used multiple times" in message:
            raise _UsageFailure(self.command_path, "conflicting_arguments", message)
        if "invalid choice:" in message or "invalid " in message:
            argument = message.partition(":")[0].removeprefix("argument ")
            raise _UsageFailure(self.command_path, "invalid_value", "Invalid argument value.", argument)
        raise _UsageFailure(self.command_path, "invalid_value", message)

    def print_help(self, file: TextIO | None = None) -> NoReturn:
        target = self._help_target or self
        raise _ControlRequest("help", target.command_path)

    def format_help(self) -> str:
        if self._help_target is not None:
            return self._help_target.format_help()
        return super().format_help()

    def _check_value(self, action: argparse.Action, value: Any) -> None:
        if isinstance(action, argparse._SubParsersAction) and value not in action.choices:
            raise _UsageFailure(self.command_path, "unknown_command", "Unrecognized command. Use --help for available commands.")
        super()._check_value(action, value)

    def _show_command_help(self, path: Sequence[str]) -> None:
        target = self
        for index, name in enumerate(path):
            if name == "help" and index == len(path) - 1 and name in target._help_commands:
                break
            child = target._help_commands.get(name)
            if child is None or name == "help":
                raise _UsageFailure(target.command_path, "unknown_command", "Unrecognized help target.")
            target = child
        target.print_help()

    def parse_known_args(self, args: Any = None, namespace: Any = None) -> Any:
        arguments = list(sys.argv[1:] if args is None else args)
        if (not arguments and not self._parsing_control_prefix
                and (self._help_commands or self._capture_parser is not None)):
            if namespace is None:
                namespace = argparse.Namespace()
            target = self._help_target or self
            namespace._implicit_help = _ControlRequest("help", target.command_path)
            return namespace, []
        if self._help_commands and not self._parsing_control_prefix:
            if arguments and arguments[0] == "help":
                self._show_command_help(arguments[1:])
        if self._capture_parser is not None and (
            not arguments or arguments[0] not in {*self._help_commands, "-h", "--help"}
        ):
            return self._capture_parser.parse_known_args(arguments, namespace)
        if not self._intermixed or self._parsing_intermixed:
            return super().parse_known_args(arguments, namespace)
        self._parsing_intermixed = True
        try:
            literal_arguments = []
            if "--" in arguments:
                boundary = arguments.index("--")
                arguments, literal_arguments = arguments[:boundary], arguments[boundary + 1:]
            parsed, extras = self.parse_known_intermixed_args(arguments, namespace)
            if literal_arguments:
                # Both intermixed grammars have one variadic string positional.
                # Keep its literal tail out of Python 3.11's second option pass.
                positional, = self._get_positional_actions()
                values = getattr(parsed, positional.dest)
                setattr(parsed, positional.dest, [*values, *literal_arguments])
            return parsed, extras
        finally:
            self._parsing_intermixed = False


@dataclass(frozen=True)
class CompletionBinding:
    command: str
    export: str
    fields: tuple[tuple[str, str], ...]

    def invoke(self, args: argparse.Namespace, runtime: NativeRuntime, repo_root: str) -> Any:
        request = {native: getattr(args, public) for public, native in self.fields
                   if getattr(args, public) is not None}
        return runtime.call(self.export, repo_root, request)


@dataclass(frozen=True)
class BindingCommand:
    positional: tuple[str, ...] = ()
    options: tuple[tuple[str, str], ...] = ()
    payload: tuple[tuple[str, str], ...] = ()
    repository: bool = True
    requires: tuple[tuple[str, str], ...] = ()
    conflicts: tuple[tuple[str, str], ...] = ()
    argument_validators: tuple[tuple[str, str], ...] = ()
    requires_any: tuple[tuple[str, tuple[str, ...]], ...] = ()

    def invoke(self, export: str, args: argparse.Namespace, runtime: NativeRuntime, repo_root: str) -> Any:
        positional = [repo_root] if self.repository else []
        positional.extend(getattr(args, name) for name in self.positional)
        options = {
            native: getattr(args, public)
            for public, native in self.options
            if getattr(args, public) is not None
        }
        if self.payload:
            options["payload"] = {native: getattr(args, public) for public, native in self.payload
                                  if getattr(args, public) is not None}
        return runtime.call(export, *positional, **options)


def _compatibility_option(container: argparse._ActionsContainer, canonical: str, alias: str, **kwargs: Any) -> None:
    action = container.add_argument(canonical, **kwargs)
    # Register the same action for parsing so repetition and conflicts use the
    # canonical option. Keep only its public spelling in help and diagnostics.
    container._option_string_actions[alias] = action


def _scope(parser: argparse.ArgumentParser) -> None:
    scope = parser.add_mutually_exclusive_group()
    scope.add_argument("--local", action="store_true")
    scope.add_argument("--remote", dest="remote_name")


SCOPE_OPTIONS = (("local", "local"), ("remote_name", "remote_name"))
AUTHOR_MODES = ("human_only", "human_with_ai_assist", "ai_with_human_review", "ai_only_experimental")


def _usize(text: str) -> int:
    digits = text[1:] if text.startswith("+") else text
    if not digits or not digits.isascii() or not digits.isdecimal():
        raise argparse.ArgumentTypeError("value must be an unsigned integer")
    value = int(text)
    if value > 2**64 - 1:
        raise argparse.ArgumentTypeError("value exceeds the native unsigned integer range")
    return value


def _i64(text: str) -> int:
    digits = text[1:] if text.startswith(("+", "-")) else text
    if not digits or not digits.isascii() or not digits.isdecimal():
        raise argparse.ArgumentTypeError("value must be a signed integer")
    value = int(text)
    if not -(2**63) <= value <= 2**63 - 1:
        raise argparse.ArgumentTypeError("value exceeds the native signed integer range")
    return value


def _u32(text: str) -> int:
    value = _usize(text)
    if value > 2**32 - 1:
        raise argparse.ArgumentTypeError("value exceeds the unsigned 32-bit integer range")
    return value


def _repository_jobs_limit(text: str) -> int:
    value = _u32(text)
    if not 1 <= value <= 1000:
        raise argparse.ArgumentTypeError("limit must be an integer from 1 through 1000")
    return value


def _remote_recovery_jobs(text: str) -> int:
    try:
        value = _usize(text)
    except argparse.ArgumentTypeError as error:
        raise argparse.ArgumentTypeError("jobs must be an integer from 1 through 64") from error
    if not 1 <= value <= 64:
        raise argparse.ArgumentTypeError("jobs must be from 1 through 64")
    return value


def _positive_usize(text: str) -> int:
    value = _usize(text)
    if value == 0:
        raise argparse.ArgumentTypeError("value must be greater than zero")
    return value


def _f64(text: str) -> float:
    if not text.isascii() or text != text.strip() or "_" in text:
        raise argparse.ArgumentTypeError("value must be a floating-point number")
    try:
        return float(text)
    except ValueError as error:
        raise argparse.ArgumentTypeError("value must be a floating-point number") from error


def _task_reference(text: str) -> str:
    value = text.strip()
    if not value or (value.isascii() and value.isdecimal()):
        raise argparse.ArgumentTypeError("Task ID must be non-empty and non-numeric")
    return value


def _patchset_reference(text: str) -> str:
    value = text.strip()
    if not value:
        raise argparse.ArgumentTypeError("Patchset ID must be non-empty")
    if value.isascii() and value.isdecimal():
        raise argparse.ArgumentTypeError("public Patchset reference required; use TASK_ID/P-##")
    return value


def _option_label(name: str) -> str:
    return {"abort_merge": "--abort", "continue_merge": "--continue",
            "start_line": "--start", "end_line": "--end", "snapshot_id": "--commit",
            "patchset_id": "--patchset", "remote_name": "--remote",
            "via_parent_snapshot_id": "--via-parent", "snapshot": "--to",
            "snapshot_message": "--commit-message", "line_name": "--branch",
            "base_line": "--base-branch", "fork_snapshot": "--fork-commit", "from_snapshot": "--from-commit",
            "name": "NAME"}.get(name, "--" + name.replace("_", "-"))


def _provided(value: Any) -> bool:
    return value is not None and value is not False


def build_parser() -> argparse.ArgumentParser:
    parser = _ArgumentParser(prog="ait", allow_abbrev=False)
    parser.set_defaults(completion_binding=None)
    parser.add_argument("-V", "--version", action=_ShowVersion)
    commands = parser.add_subparsers(dest="command", required=True)

    def command(parent: Any, name: str, binding: BindingCommand, **kwargs: Any) -> Any:
        item = parent.add_parser(name, allow_abbrev=False, **kwargs)
        item.set_defaults(binding=binding, operation=".".join(item.command_path))
        return item

    def completion(item: argparse.ArgumentParser, operation: str, export: str,
                   fields: tuple[tuple[str, str], ...]) -> None:
        item.set_defaults(completion_binding=CompletionBinding(operation, export, fields), operation=operation)

    def identity_fields(*names: str) -> tuple[tuple[str, str], ...]:
        return tuple((name, name) for name in names)

    init = command(commands, "init", BindingCommand(options=(("policy_profile", "policy_profile"),
                                       ("repair_existing", "repair_existing"))))
    init.add_argument("--policy-profile", default="prototype")
    init.add_argument("--repair-existing", action="store_true")
    status = command(commands, "status", BindingCommand())
    completion(status, "status", "cli_status", ())

    for verb in ("pull", "push"):
        options = (("remote_name", "remote_name"), ("line_name", "line_name"))
        if verb == "pull":
            options += (("merge", "merge"), ("restore", "restore"), ("force", "force"))
        item = command(commands, verb, BindingCommand(
            options=options,
            requires=(("merge", "restore"), ("force", "restore")) if verb == "pull" else (),
            conflicts=(("force", "merge"),) if verb == "pull" else ()))
        item.add_argument("--remote", dest="remote_name")
        _compatibility_option(item, "--branch", "--line", dest="line_name", metavar="BRANCH")
        if verb == "pull":
            item.add_argument("--merge", action="store_true")
            item.add_argument("--restore", action="store_true")
            item.add_argument("--force", action="store_true")
        request = (("remote_name", "remote_name"), ("line_name", "branch_name")) + options[2:]
        completion(item, verb, "cli_" + verb, request)

    diff = command(commands, "diff", BindingCommand(("paths",)), intermixed=True)
    diff.add_argument("paths", nargs="*", metavar="PATH")
    mode = diff.add_mutually_exclusive_group()
    mode.add_argument("--name-only", action="store_true")
    mode.add_argument("--stat", action="store_true")
    completion(diff, "diff", "cli_diff", identity_fields("paths"))
    blame_options = ("line", "start_line", "end_line", "snapshot_id", "via_parent_snapshot_id",
                     "patchset_id", "remote_name", "plan_id", "plan_ref")
    blame = command(commands, "blame", BindingCommand(("path",), tuple((field, field) for field in blame_options), requires=(("start_line", "end_line"), ("end_line", "start_line"),
        ("via_parent_snapshot_id", "snapshot_id"), ("remote_name", "patchset_id")), conflicts=(("line", "end_line"),), argument_validators=(("patchset_id", "validate_public_patchset_argument"),)))
    blame.add_argument("path", metavar="PATH")
    selection = blame.add_mutually_exclusive_group()
    selection.add_argument("--line", type=_positive_usize)
    selection.add_argument("--start", dest="start_line", type=_positive_usize)
    blame.add_argument("--end", dest="end_line", type=_positive_usize)
    baseline = blame.add_mutually_exclusive_group()
    _compatibility_option(baseline, "--commit", "--snapshot", dest="snapshot_id", metavar="COMMIT_ID")
    baseline.add_argument("--patchset", dest="patchset_id")
    baseline.add_argument("--plan-id")
    baseline.add_argument("--plan-ref")
    blame.add_argument("--via-parent", dest="via_parent_snapshot_id", metavar="VIA_PARENT_COMMIT_ID")
    blame.add_argument("--remote", dest="remote_name")
    completion(blame, "blame", "cli_blame",
               identity_fields("path", "line", "start_line", "end_line", "patchset_id", "remote_name", "plan_id", "plan_ref")
               + (("snapshot_id", "commit_id"), ("via_parent_snapshot_id", "via_parent_commit_id")))

    git = commands.add_parser("git", allow_abbrev=False).add_subparsers(required=True)
    migrate = command(git, "migrate", BindingCommand(("staging_root",), (("apply", "apply"),)))
    migrate.add_argument("--staging-root", required=True)
    migrate.add_argument("--apply", action="store_true")
    recover = command(git, "recover", BindingCommand(options=(("apply", "apply"),)))
    recover.add_argument("--apply", action="store_true")
    importer = command(git, "import", BindingCommand(
        ("source",),
        (("all_branches_and_tags", "all_branches_and_tags"), ("dry_run", "dry_run"))))
    importer.add_argument("source", metavar="SOURCE")
    importer.add_argument("--all-branches-and-tags", action="store_true")
    importer.add_argument("--dry-run", action="store_true")
    exporter = command(git, "export", BindingCommand(("target",), (("dry_run", "dry_run"),
        ("generation", "generation"), ("git_object", "git_object")), requires=(("git_object", "generation"),)))
    exporter.add_argument("target", metavar="TARGET")
    exporter.add_argument("--generation")
    exporter.add_argument("--git-object")
    exporter.add_argument("--dry-run", action="store_true")
    restore = command(git, "restore", BindingCommand(("generation", "git_object", "target")))
    restore.add_argument("--generation", required=True)
    restore.add_argument("--git-object", required=True)
    restore.add_argument("--target", required=True)
    mirror = command(git, "mirror", BindingCommand(("endpoint", "direction"), (("dry_run", "dry_run"),)))
    mirror.add_argument("endpoint", metavar="ENDPOINT")
    mirror.add_argument("--direction", choices=("inbound", "outbound", "bidirectional"), required=True)
    mirror.add_argument("--dry-run", action="store_true")

    maintenance = commands.add_parser("gc", allow_abbrev=False).add_subparsers(required=True)
    for verb in ("stats", "validate", "prune"):
        item = command(maintenance, verb, BindingCommand(options=(("apply", "apply"),) if verb == "prune" else ()))
        if verb == "prune":
            item.add_argument("--apply", action="store_true")

    binary_db = commands.add_parser("binary-db", allow_abbrev=False).add_subparsers(required=True)
    for verb, arguments in (
        ("upgrade-u64-seconds", ("repo_root", "generation_root", "source_time_width")),
        ("agent-pool50", ("repo_root", "generation_root")),
    ):
        item = command(binary_db, verb, BindingCommand(arguments, (("activate", "activate"),), repository=False))
        item.add_argument("--repo-root", default=".")
        item.add_argument("--generation-root", required=True)
        if verb == "upgrade-u64-seconds":
            item.add_argument("--source-time-width", required=True)
        item.add_argument("--activate", action="store_true")

    source_cache = commands.add_parser("current-source-cache", allow_abbrev=False).add_subparsers(required=True)
    run_cli = source_cache.add_parser("run-cli", help=argparse.SUPPRESS, allow_abbrev=False)
    run_cli.set_defaults(operation="current-source-cache.run-cli")
    run_cli.add_argument("--metadata-path")
    run_cli.add_argument("--core-repo-root")
    run_cli.add_argument("child", nargs=argparse.REMAINDER)

    cache_keywords = tuple((field, field) for field in
        ("ext_suffix", "rustflags", "worker_id", "core_source_fingerprint", "server_source_fingerprint"))

    def cache_path_options(item: argparse.ArgumentParser) -> None:
        item.add_argument("--namespace-root", required=True)
        item.add_argument("--core-repo-root", required=True)
        item.add_argument("--ext-suffix", required=True)
        item.add_argument("--rustflags", default="")
        item.add_argument("--worker-id", default="shared")
        item.add_argument("--core-source-fingerprint")
        item.add_argument("--server-source-fingerprint")

    contract = command(source_cache, "contract", BindingCommand(
        ("namespace_root", "core_repo_root"),
        cache_keywords,
        repository=False))
    cache_path_options(contract)
    for verb in ("mark-building", "activate"):
        options = cache_keywords + (("extra_json", "extra_json"),)
        if verb == "activate":
            options += (("register_lease", "register_lease"), ("owner_pid", "owner_pid"))
        item = command(source_cache, verb, BindingCommand(
            ("namespace_root", "core_repo_root", "source_mtime_ns"),
            options,
            repository=False,
            requires=(("owner_pid", "register_lease"),) if verb == "activate" else ()))
        cache_path_options(item)
        item.add_argument("--source-mtime-ns", type=_usize, required=True)
        item.add_argument("--extra-json", default="{}")
        if verb == "activate":
            item.add_argument("--register-lease", action="store_true")
            item.add_argument("--owner-pid", type=_u32)
    release = command(source_cache, "release-lease", BindingCommand(
        ("lease_path", "namespace_root"),
        (("remove_unleased_ready", "remove_unleased_ready"),),
        repository=False))
    release.add_argument("--lease-path", required=True)
    release.add_argument("--namespace-root", required=True)
    release.add_argument("--remove-unleased-ready", action="store_true")
    prune = command(source_cache, "prune", BindingCommand(("namespace_root",), tuple((field, field) for field in
        ("now", "idle_ttl_seconds", "build_stale_seconds", "max_bytes", "remove_unleased_ready")), repository=False))
    prune.add_argument("--namespace-root", required=True)
    prune.add_argument("--now", type=_f64)
    for field in ("idle_ttl_seconds", "build_stale_seconds", "max_bytes"):
        prune.add_argument("--" + field.replace("_", "-"), type=_usize)
    prune.add_argument("--remove-unleased-ready", action="store_true")
    seed = command(source_cache, "seed-canonical", BindingCommand(("namespace_root", "core_repo_root", "repo_root",
        "canonical_repo_root", "core_source_mtime_ns"), cache_keywords, repository=False))
    cache_path_options(seed)
    seed.add_argument("--repo-root", required=True)
    seed.add_argument("--canonical-repo-root", required=True)
    seed.add_argument("--core-source-mtime-ns", type=_usize, required=True)
    for verb, fields in (
        ("extension-fresh", ("metadata_path", "extension_path", "source_mtime_ns", "source_fingerprint")),
        ("binary-fresh", ("metadata_path", "binary_path", "metadata_fingerprint_key", "metadata_source_mtime_key",
                          "metadata_mtime_key", "metadata_sha_key", "source_mtime_ns", "source_fingerprint")),
    ):
        item = command(source_cache, verb, BindingCommand(fields, repository=False))
        for field in fields:
            item.add_argument("--" + field.replace("_", "-"), type=_usize if field == "source_mtime_ns" else str, required=True)
    for verb in ("core-fingerprint", "server-fingerprint", "core-mtime", "server-mtime"):
        item = command(source_cache, verb, BindingCommand(("repo_root",), repository=False))
        item.add_argument("repo_root")

    releases = commands.add_parser("release", allow_abbrev=False).add_subparsers(required=True)
    adapters = releases.add_parser("adapter", allow_abbrev=False).add_subparsers(required=True)
    for verb in ("check", "build"):
        item = command(adapters, verb, BindingCommand(("version",), (("line_name", "line_name"), ("target", "target"))))
        item.add_argument("--version", required=True)
        _compatibility_option(item, "--branch", "--line", dest="line_name", metavar="BRANCH_NAME", default="main")
        item.add_argument("--target")
    candidates = releases.add_parser("candidate", allow_abbrev=False).add_subparsers(required=True)
    candidate = command(candidates, "create", BindingCommand(("version",), tuple((field, field) for field in
        ("line_name", "profile", "channel", "public_source_root"))))
    candidate.add_argument("--version", required=True)
    _compatibility_option(candidate, "--branch", "--line", dest="line_name", metavar="BRANCH_NAME", default="main")
    candidate.add_argument("--profile")
    candidate.add_argument("--channel", choices=("rc", "stable"))
    candidate.add_argument("--public-source-root", help=argparse.SUPPRESS)
    for verb in ("check", "build"):
        fields = ("receipts", "public_source_root")
        fields += ("tests_command", "skip_tests_reason") if verb == "check" else ("native_matrix_dir", "native_command_dir")
        item = command(releases, verb, BindingCommand(("release_id",), tuple((field, field) for field in fields)))
        item.add_argument("release_id", metavar="RELEASE_ID")
        for field in fields:
            options = {"help": argparse.SUPPRESS} if field == "public_source_root" else {}
            item.add_argument("--" + field.replace("_", "-"), **options)
    source_fields = ("target", "source_dir", "runner", "runner_image", "rust_toolchain", "rustc_path")
    native_source = command(releases, "native-source", BindingCommand(
        ("release_id",),
        tuple((field, field) for field in source_fields)))
    native_source.add_argument("release_id", metavar="RELEASE_ID")
    for field in source_fields:
        native_source.add_argument("--" + field.replace("_", "-"), required=True)
    bundle = command(releases, "native-bundle", BindingCommand(("release_id", "native_matrix_dir")))
    bundle.add_argument("release_id", metavar="RELEASE_ID")
    bundle.add_argument("--native-matrix-dir", required=True)
    for verb in ("package", "promote"):
        item = command(releases, verb, BindingCommand(
            ("release_id", "channel"),
            (("public_source_root", "public_source_root"),)))
        item.add_argument("release_id", metavar="RELEASE_ID")
        item.add_argument("--channel", choices=("homebrew", "apt", "winget", "pypi", "npm") if verb == "package" else ("rc", "stable"),
                          required=True)
        item.add_argument("--public-source-root", help=argparse.SUPPRESS)
    formula = command(releases, "formula", BindingCommand(("release_id", "name"), (("python_formula", "python_formula"),)))
    formula.add_argument("release_id", metavar="RELEASE_ID")
    formula.add_argument("--name", required=True)
    formula.add_argument("--python-formula")
    for verb in ("show", "publish"):
        options = (("remote_name", "remote_name"),)
        if verb == "show":
            options += (("public_source_root", "public_source_root"),)
        item = command(releases, verb, BindingCommand(("release_id",), options))
        item.add_argument("release_id", metavar="RELEASE_ID")
        item.add_argument("--remote", dest="remote_name")
        if verb == "show":
            item.add_argument("--public-source-root", help=argparse.SUPPRESS)

    config = commands.add_parser("config", allow_abbrev=False).add_subparsers(required=True)
    command(config, "show", BindingCommand())
    config_fields = (
        "agent_teams", "plan_language", "plan_style", "sprint", "default_author_mode",
        "default_model", "task_review", "task_worktree_alias_root",
        "task_worktree_main_seed_ram_max_bytes", "id_namespace_prefix", "user_name",
        "user_email", "post_finish_hooks",
    )
    setter = command(config, "set", BindingCommand(payload=tuple((field, field) for field in config_fields)))
    config_choices = {"agent_teams": ("enabled", "disabled"), "plan_style": ("concise", "detailed"),
                      "sprint": ("on", "off"), "default_author_mode": AUTHOR_MODES,
                      "task_review": ("required", "automatic")}
    for field in config_fields:
        options = {"type": _i64 if field.endswith("_bytes") else str}
        if field in config_choices:
            options["choices"] = config_choices[field]
        setter.add_argument("--" + field.replace("_", "-"), **options)
    unset = command(config, "unset", BindingCommand(("key",)))
    unset.add_argument("key", choices=("plan-language", "plan-style", "default-author-mode", "default-model",
        "task-review", "task-worktree-alias-root", "task-worktree-main-seed-ram-max-bytes",
        "id-namespace-prefix", "user-name", "user-email", "post-finish-hooks"))

    remote = commands.add_parser("remote", allow_abbrev=False).add_subparsers(required=True)
    add = command(remote, "add", BindingCommand(payload=(
        ("name", "name"), ("url", "url"), ("make_default", "make_default"))))
    add.add_argument("name")
    add.add_argument("url")
    add.add_argument("--default", dest="make_default", action="store_true")
    command(remote, "list", BindingCommand())
    recover_head = command(remote, "recover-head", BindingCommand(
        options=(("remote_name", "remote_name"), ("jobs", "jobs"), ("apply", "apply"))))
    recover_head.add_argument("--remote", dest="remote_name")
    recover_head.add_argument("--jobs", type=_remote_recovery_jobs, default=8)
    recover_head.add_argument("--apply", action="store_true")

    externals = commands.add_parser("external", allow_abbrev=False).add_subparsers(required=True)
    status = command(externals, "status", BindingCommand())
    completion(status, "external.status", "cli_external_status", ())
    doctor = command(externals, "doctor", BindingCommand(options=(("fail_on_blocking", "fail_on_blocking"),)))
    doctor.add_argument("--fail-on-blocking", action="store_true")
    update = command(externals, "update", BindingCommand(options=tuple((field, field) for field in
        ("name", "snapshot", "latest", "locked", "validate", "no_recursive")), requires=(("snapshot", "name"), ("latest", "name")), requires_any=(("name", ("snapshot", "latest")),), conflicts=(("locked", "name"), ("locked", "snapshot"), ("locked", "latest"))))
    update.add_argument("name", nargs="?")
    selection = update.add_mutually_exclusive_group()
    selection.add_argument("--to", dest="snapshot", metavar="COMMIT")
    selection.add_argument("--latest", action="store_true")
    update.add_argument("--locked", action="store_true")
    update.add_argument("--validate", action="store_true")
    update.add_argument("--no-recursive", action="store_true")
    completion(update, "external.update", "cli_external_update",
               identity_fields("name", "latest", "locked", "validate", "no_recursive") + (("snapshot", "commit_id"),))
    link = command(externals, "link", BindingCommand(("name", "path")))
    link.add_argument("name")
    link.add_argument("path")
    unlink = command(externals, "unlink", BindingCommand(("name",)))
    unlink.add_argument("name")
    completion(unlink, "external.unlink", "cli_external_unlink", identity_fields("name"))

    teams = commands.add_parser("team", allow_abbrev=False).add_subparsers(required=True)
    command(teams, "contacts", BindingCommand())
    sessions = teams.add_parser("session", allow_abbrev=False).add_subparsers(required=True)
    ensure = command(sessions, "ensure", BindingCommand(("agent",), (("role", "role"),)))
    ensure.add_argument("--agent", type=_u32, required=True)
    ensure.add_argument("--role", type=_u32)
    acknowledge = command(sessions, "acknowledge", BindingCommand(("activation",)))
    acknowledge.add_argument("--activation", required=True)

    repositories = commands.add_parser("repo", allow_abbrev=False).add_subparsers(required=True)
    remote_options = (("remote_name", "remote_name"),)
    for verb in ("show", "ci-capabilities", "retire", "restore"):
        options = remote_options + ((("abort", "abort"),) if verb == "retire" else ())
        query = command(repositories, verb, BindingCommand(options=options))
        query.add_argument("--remote", dest="remote_name")
        if verb == "retire":
            query.add_argument("--abort", action="store_true")
    job_options = remote_options + (("worker_job_index", "worker_job_index"),
                                   ("state", "state"), ("limit", "limit"))
    jobs = command(repositories, "jobs", BindingCommand(
        options=job_options,
        conflicts=(("worker_job_index", "state"), ("worker_job_index", "limit"))))
    jobs.add_argument("--remote", dest="remote_name")
    jobs.add_argument("--worker-job-index", type=_u32)
    jobs.add_argument("--state", choices=("queued", "running", "succeeded", "failed"))
    jobs.add_argument("--limit", type=_repository_jobs_limit)

    auth = commands.add_parser("auth", allow_abbrev=False).add_subparsers(required=True)
    for verb in ("whoami", "bindings", "grant"):
        options = (("remote_name", "remote_name"), ("repo_name", "repo_name"))
        if verb == "grant":
            options += (("actor_identity", "actor_identity"), ("roles", "roles"))
        item = command(auth, verb, BindingCommand(options=options))
        item.add_argument("--remote", dest="remote_name")
        item.add_argument("--repo", dest="repo_name")
        if verb == "grant":
            item.add_argument("--actor", dest="actor_identity", required=True)
            item.add_argument("--role", dest="roles", action="append", default=[])

    doctor = commands.add_parser("doctor", allow_abbrev=False).add_subparsers(required=True)
    command(doctor, "memory-root", BindingCommand())
    command(doctor, "runtime-root", BindingCommand())
    command(doctor, "plan-authority", BindingCommand())
    queue = commands.add_parser("queue", allow_abbrev=False).add_subparsers(required=True)
    summary = command(queue, "summary", BindingCommand(options=(("remote_name", "remote_name"),)))
    summary.add_argument("--remote", dest="remote_name")
    completion(summary, "queue.summary", "cli_queue_summary", identity_fields("remote_name"))

    plans = commands.add_parser("plan", allow_abbrev=False).add_subparsers(required=True)
    listing = command(plans, "list", BindingCommand(options=SCOPE_OPTIONS))
    _scope(listing)
    listing.add_argument("--all", action="store_true")
    revisions = command(plans, "revisions", BindingCommand(("plan_id",), SCOPE_OPTIONS))
    revisions.add_argument("plan_id")
    revisions.add_argument("--all", action="store_true")
    _scope(revisions)
    for verb in ("show", "items", "inspect"):
        query = command(plans, verb, BindingCommand(("plan_id",), SCOPE_OPTIONS + (("revision", "revision"),)))
        query.add_argument("plan_id")
        query.add_argument("--revision")
        _scope(query)
    candidates = command(plans, "candidates", BindingCommand(options=SCOPE_OPTIONS +
        (("include_all", "include_all"), ("contains", "contains"))))
    candidates.add_argument("--all", dest="include_all", action="store_true")
    candidates.add_argument("--contains")
    _scope(candidates)
    sync = command(plans, "sync", BindingCommand(("target",), SCOPE_OPTIONS +
        (("plan_ref", "plan_ref"), ("prune", "prune"), ("reconcile", "reconcile"))))
    sync.add_argument("target")
    sync.add_argument("--plan-ref")
    sync.add_argument("--prune", action="store_true")
    sync.add_argument("--reconcile", action="store_true")
    _scope(sync)

    workflows = commands.add_parser("workflow", allow_abbrev=False).add_subparsers(required=True)
    for verb in ("ready", "finish"):
        operation_options = (("apply", "apply"), ("remote_name", "remote_name"),
                             ("expected_identity", "expected_identity_path"))
        apply_fields = (("snapshot_message", "summary", "tests", "lint", "security", "license", "author_mode", "model", "run_ci_once")
                        if verb == "ready" else ("reviewer", "review_message"))
        binding = BindingCommand(
            ("task_id",),
            operation_options + tuple((field, field) for field in apply_fields),
            requires=tuple((field, "apply") for field in apply_fields))
        item = command(workflows, verb, binding)
        item.add_argument("task_id")
        item.add_argument("--apply", action="store_true")
        item.add_argument("--remote", dest="remote_name")
        item.add_argument("--expected-identity")
        for field in apply_fields:
            options = {"action": "store_true"} if field == "run_ci_once" else {}
            if field == "author_mode":
                options["choices"] = AUTHOR_MODES
            if field == "snapshot_message":
                _compatibility_option(item, "--commit-message", "--snapshot-message", dest=field, metavar="COMMIT_MESSAGE")
            else:
                item.add_argument("--" + field.replace("_", "-"), dest=field, **options)
        request_fields = tuple((field, "commit_message" if field == "snapshot_message" else field)
                               for field in apply_fields)
        completion(item, "workflow." + verb, "cli_workflow_" + verb,
                   (("task_id", "task_id"),) + operation_options + request_fields)
    reconcile = command(workflows, "reconcile", BindingCommand(options=(("remote_name", "remote_name"), ("task_id", "task_id"),
        ("apply", "apply"), ("safe_only", "safe_only"), ("scheduled", "scheduled"), ("limit", "limit")), requires=(("scheduled", "apply"),)))
    reconcile.add_argument("--remote", dest="remote_name")
    reconcile.add_argument("--task", dest="task_id")
    mode = reconcile.add_mutually_exclusive_group()
    mode.add_argument("--apply", action="store_true")
    mode.add_argument("--dry-run", action="store_true")
    reconcile.add_argument("--safe-only", action="store_true")
    reconcile.add_argument("--scheduled", action="store_true")
    reconcile.add_argument("--limit", type=_usize, default=100)
    guide = command(workflows, "guide", BindingCommand(("topic",)))
    guide.add_argument("topic", nargs="?")

    line = commands.add_parser("branch", allow_abbrev=False)
    lines = line.add_subparsers(required=True)
    listing = command(lines, "list", BindingCommand(options=(
        ("all", "include_all"), ("archived", "archived"), ("remote_name", "remote_name"))))
    line_scope = listing.add_mutually_exclusive_group()
    line_scope.add_argument("--all", action="store_true")
    line_scope.add_argument("--archived", action="store_true")
    listing.add_argument("--remote", dest="remote_name")
    completion(listing, "branch.list", "cli_branch_list",
               (("all", "all"), ("archived", "archived"), ("remote_name", "remote_name")))
    create = command(lines, "create", BindingCommand(
        ("name",),
        (("from_snapshot", "from_snapshot"), ("switch", "switch"))))
    create.add_argument("name")
    _compatibility_option(create, "--from-commit", "--from-snapshot", dest="from_snapshot", metavar="COMMIT")
    create.add_argument("--switch", action="store_true")
    completion(create, "branch.create", "cli_branch_create",
               (("name", "name"), ("from_snapshot", "from_commit_id"), ("switch", "switch")))
    show = command(lines, "show", BindingCommand(options=(
        ("name", "name"), ("remote_name", "remote_name"))))
    show.add_argument("name", nargs="?")
    show.add_argument("--remote", dest="remote_name")
    completion(show, "branch.show", "cli_branch_show", (("name", "name"), ("remote_name", "remote_name")))
    switch = command(lines, "switch", BindingCommand(
        ("name",),
        (("restore", "restore"), ("force", "force")),
        requires=(("force", "restore"),)))
    switch.add_argument("name")
    switch.add_argument("--restore", action="store_true")
    switch.add_argument("--force", action="store_true")
    completion(switch, "branch.switch", "cli_branch_switch",
               (("name", "name"), ("restore", "restore"), ("force", "force")))
    for verb, positions in (("archive", ("name",)), ("rename", ("old_name", "new_name")),
                            ("delete", ("name",))):
        options = (("remote_name", "remote_name"),)
        if verb == "delete":
            options += (("yes", "confirm"),)
        item = command(lines, verb, BindingCommand(positions, options))
        for name in positions:
            item.add_argument(name)
        item.add_argument("--remote", dest="remote_name")
        if verb == "delete":
            item.add_argument("--yes", action="store_true", required=True)
            completion(item, "branch.delete", "cli_branch_delete",
                       (("name", "name"), ("remote_name", "remote_name"), ("yes", "apply")))
        elif verb == "archive":
            completion(item, "branch.archive", "cli_branch_archive", (("name", "name"), ("remote_name", "remote_name")))
        else:
            completion(item, "branch.rename", "cli_branch_rename",
                       (("old_name", "old_name"), ("new_name", "new_name"), ("remote_name", "remote_name")))
    merge = command(lines, "merge", BindingCommand(options=(
        ("source", "source"), ("message", "message"), ("continue_merge", "continue_merge"),
        ("abort_merge", "abort_merge")), conflicts=(("abort_merge", "message"),)))
    selection = merge.add_mutually_exclusive_group()
    selection.add_argument("source", nargs="?")
    selection.add_argument("--continue", dest="continue_merge", action="store_true")
    selection.add_argument("--abort", dest="abort_merge", action="store_true")
    merge.add_argument("--message")
    completion(merge, "branch.merge", "cli_branch_merge",
               (("source", "source"), ("message", "message"),
                ("continue_merge", "continue_merge"), ("abort_merge", "abort_merge")))
    cleanup = command(lines, "cleanup", BindingCommand(options=(
        ("idle_for", "idle_for"), ("cleanup_kind", "cleanup_kind"), ("limit", "limit"),
        ("include_protected", "include_protected"), ("yes", "apply"))))
    cleanup.add_argument("--idle-for", default="7d")
    cleanup.add_argument("--kind", dest="cleanup_kind")
    cleanup.add_argument("--limit", type=_usize)
    cleanup.add_argument("--include-protected", action="store_true")
    cleanup.add_argument("--all", action="store_true")
    cleanup.add_argument("--yes", action="store_true")
    completion(cleanup, "branch.cleanup", "cli_branch_cleanup",
               (("idle_for", "idle_for"), ("cleanup_kind", "kind"), ("limit", "limit"),
                ("include_protected", "include_protected"), ("yes", "apply"), ("all", "all")))

    tasks = commands.add_parser("task", allow_abbrev=False).add_subparsers(required=True)
    start_options = (("human_progress", "human_progress"),) + SCOPE_OPTIONS + (
        ("title", "title"), ("edit_root", "edit_root"), ("target_branch", "target_branch"),
    )
    start = command(tasks, "start", BindingCommand(("intent",), start_options + (("source", "source"),)))
    source = start.add_mutually_exclusive_group(required=True)
    source.add_argument("--title")
    source.add_argument("--from", dest="source")
    start.add_argument("--intent", required=True)
    start.add_argument("--edit-root")
    _compatibility_option(start, "--target-branch", "--target-line", dest="target_branch")
    _scope(start)
    start.set_defaults(human_progress=False)
    completion(start, "task.start", "cli_task_start",
               (("intent", "intent"), ("source", "source")) + start_options)
    quick = command(tasks, "quick", BindingCommand(("intent",), start_options))
    quick.add_argument("--intent", required=True)
    quick.add_argument("--title")
    quick.add_argument("--edit-root")
    _compatibility_option(quick, "--target-branch", "--target-line", dest="target_branch")
    _scope(quick)
    quick.set_defaults(human_progress=False)
    completion(quick, "task.quick", "cli_task_quick", (("intent", "intent"),) + start_options)
    finish = command(tasks, "finish", BindingCommand(("task_id",), SCOPE_OPTIONS +
        (("message", "message"), ("sync_plan_markdown", "sync_plan_markdown"))))
    finish.add_argument("task_id")
    finish.add_argument("--message")
    finish.add_argument("--sync-plan-markdown", action="store_true")
    _scope(finish)
    completion(finish, "task.finish", "cli_task_finish", (("task_id", "task_id"),) + SCOPE_OPTIONS +
               (("message", "message"), ("sync_plan_markdown", "sync_plan_markdown")))
    listing = command(tasks, "list", BindingCommand(options=SCOPE_OPTIONS))
    _scope(listing)
    listing.add_argument("--all", action="store_true")
    list_fields = SCOPE_OPTIONS + (("all", "all"),)
    completion(listing, "task.list", "cli_task_list", list_fields)
    for verb in ("show", "audit", "abandon"):
        item = command(tasks, verb, BindingCommand(("task_id",), SCOPE_OPTIONS))
        item.add_argument("task_id")
        _scope(item)
        completion(item, "task." + verb, "cli_task_" + verb, (("task_id", "task_id"),) + SCOPE_OPTIONS)

    worktrees = commands.add_parser("worktree", allow_abbrev=False).add_subparsers(required=True)
    status = command(worktrees, "status", BindingCommand(
        options=(("name", "name"), ("snapshot_id", "snapshot_id"), ("line_name", "line_name"))))
    status.add_argument("name", nargs="?")
    _compatibility_option(status, "--commit", "--snapshot", dest="snapshot_id", metavar="COMMIT")
    _compatibility_option(status, "--branch", "--line", dest="line_name", metavar="BRANCH")
    status.add_argument("--verbose", action="store_true")
    worktree_selection = (("name", "name"), ("snapshot_id", "commit_id"), ("line_name", "branch_name"))
    completion(status, "worktree.status", "cli_worktree_status", worktree_selection)
    show = command(worktrees, "show", BindingCommand(options=(("name", "name"),)))
    show.add_argument("name", nargs="?")
    completion(show, "worktree.show", "cli_worktree_show", identity_fields("name"))
    path = command(worktrees, "path", BindingCommand(options=(("name", "name"),)),
        aliases=["open"])
    path.add_argument("name", nargs="?")
    path.add_argument("--shell", dest="shell_output", action="store_true")
    completion(path, "worktree.path", "cli_worktree_path", identity_fields("name"))
    for verb in ("list", "doctor"):
        item = command(worktrees, verb, BindingCommand(options=(("refresh_status", "refresh_status"),)))
        item.add_argument("--refresh", dest="refresh_status", action="store_true")
        completion(item, "worktree." + verb, "cli_worktree_" + verb, (("refresh_status", "refresh"),))
    restore = command(worktrees, "restore", BindingCommand(options=tuple((field, field) for field in
        ("name", "snapshot_id", "line_name", "paths", "force", "dry_run"))))
    restore.add_argument("name", nargs="?")
    _compatibility_option(restore, "--commit", "--snapshot", dest="snapshot_id", metavar="COMMIT")
    _compatibility_option(restore, "--branch", "--line", dest="line_name", metavar="BRANCH")
    restore.add_argument("--path", dest="paths", action="append", default=[])
    restore.add_argument("--force", action="store_true")
    restore.add_argument("--dry-run", action="store_true")
    completion(restore, "worktree.restore", "cli_worktree_restore",
               worktree_selection + identity_fields("paths", "force", "dry_run"))
    for verb in ("cleanup-candidates", "cleanup"):
        operation = verb.replace("-", "_")
        fields = ("older_than", "cleanup_policy", "allow_manual_only")
        fields += ("include_protected",) if verb == "cleanup-candidates" else ("limit", "dry_run", "yes")
        item = command(worktrees, verb, BindingCommand(options=tuple((field, field) for field in fields)))
        item.add_argument("--older-than", default="7d")
        item.add_argument("--policy", dest="cleanup_policy")
        item.add_argument("--allow-manual-only", action="store_true")
        if verb == "cleanup-candidates":
            item.add_argument("--include-protected", action="store_true")
        else:
            item.add_argument("--limit", type=_usize)
            item.add_argument("--dry-run", action="store_true")
            item.add_argument("--yes", action="store_true")
        request = tuple((field, "apply" if field == "yes" else field) for field in fields)
        completion(item, "worktree." + verb, "cli_worktree_" + operation, request)
    prune = command(worktrees, "prune-stale", BindingCommand(options=(("dry_run", "dry_run"), ("yes", "yes"))))
    prune.add_argument("--dry-run", action="store_true")
    prune.add_argument("--yes", action="store_true")
    completion(prune, "worktree.prune-stale", "cli_worktree_prune_stale",
               (("dry_run", "dry_run"), ("yes", "apply")))
    sync = command(worktrees, "sync", BindingCommand(options=tuple((field, field) for field in
        ("name", "line_name", "all_worktrees", "force", "dry_run"))))
    sync.add_argument("name", nargs="?")
    _compatibility_option(sync, "--branch", "--line", dest="line_name", metavar="BRANCH")
    sync.add_argument("--all", dest="all_worktrees", action="store_true")
    sync.add_argument("--force", action="store_true")
    sync.add_argument("--dry-run", action="store_true")
    completion(sync, "worktree.sync", "cli_worktree_sync",
               identity_fields("name", "all_worktrees", "force", "dry_run") + (("line_name", "branch_name"),))
    for verb in ("recreate", "restore-owned-head"):
        operation = verb.replace("-", "_")
        item = command(worktrees, verb, BindingCommand(options=(("name", "name"), ("dry_run", "dry_run"))))
        item.add_argument("name", nargs="?")
        item.add_argument("--dry-run", action="store_true")
        completion(item, "worktree." + verb, "cli_worktree_" + operation, identity_fields("name", "dry_run"))
    recover = command(worktrees, "recover-task", BindingCommand(
        ("task_id",),
        (("change_ref", "change_ref"), ("remote_name", "remote_name"), ("dry_run", "dry_run"))))
    recover.add_argument("task_id", metavar="TASK_ID")
    recover.add_argument("--change", dest="change_ref", help=argparse.SUPPRESS)
    recover.add_argument("--remote", dest="remote_name")
    recover.add_argument("--dry-run", action="store_true")
    completion(recover, "worktree.recover-task", "cli_worktree_recover_task",
               identity_fields("task_id", "change_ref", "remote_name", "dry_run"))
    rebase = command(worktrees, "rebase", BindingCommand(options=tuple((field, field) for field in
        ("name", "onto_line", "continue_rebase", "abort_rebase", "dry_run"))))
    rebase.add_argument("name", nargs="?")
    rebase.add_argument("--onto", dest="onto_line", metavar="BRANCH_NAME")
    rebase.add_argument("--continue", dest="continue_rebase", action="store_true")
    rebase.add_argument("--abort", dest="abort_rebase", action="store_true")
    rebase.add_argument("--dry-run", action="store_true")
    completion(rebase, "worktree.rebase", "cli_worktree_rebase",
               identity_fields("name", "continue_rebase", "abort_rebase", "dry_run") + (("onto_line", "onto_branch"),))
    remove = command(worktrees, "remove", BindingCommand(("names",), options=tuple((field, field) for field in
        ("all_stale", "delete_path", "force", "dry_run", "yes"))), intermixed=True)
    remove.add_argument("names", nargs="*", metavar="NAME")
    remove.add_argument("--all-stale", action="store_true")
    remove.add_argument("--delete-path", action="store_true")
    remove.add_argument("--force", action="store_true")
    remove.add_argument("--dry-run", action="store_true")
    remove.add_argument("--yes", action="store_true")
    completion(remove, "worktree.remove", "cli_worktree_remove",
               identity_fields("names", "all_stale", "delete_path", "force", "dry_run") + (("yes", "apply"),))

    changes = commands.add_parser("change", allow_abbrev=False).add_subparsers(required=True)
    create = command(changes, "create", BindingCommand(
        ("task_id", "title"),
        SCOPE_OPTIONS + (("base_line", "base_line"), ("fork_snapshot", "fork_snapshot"))))
    create.add_argument("task_id")
    create.add_argument("--title", required=True)
    _compatibility_option(create, "--base-branch", "--base-line", dest="base_line", metavar="BRANCH")
    _compatibility_option(create, "--fork-commit", "--fork-snapshot", dest="fork_snapshot", metavar="COMMIT")
    _scope(create)
    completion(create, "change.create", "cli_change_create",
               identity_fields("task_id", "title") + SCOPE_OPTIONS
               + (("base_line", "base_branch"), ("fork_snapshot", "fork_commit_id")))
    listing = command(changes, "list", BindingCommand(options=SCOPE_OPTIONS))
    listing.add_argument("--all", action="store_true")
    _scope(listing)
    completion(listing, "change.list", "cli_change_list", list_fields)
    for verb in ("show", "revert", "replay", "close", "publish"):
        options = (("remote_name", "remote_name"),) if verb == "publish" else SCOPE_OPTIONS
        if verb in ("revert", "replay"):
            options += (("force", "force"), ("dry_run", "dry_run"))
        if verb == "replay":
            options += (("onto", "onto"),)
        item = command(changes, verb, BindingCommand(("reference",), options))
        item.add_argument("reference", metavar="TASK_ID[/C-##]")
        if verb == "publish":
            item.add_argument("--remote", dest="remote_name")
        else:
            _scope(item)
        if verb in ("revert", "replay"):
            item.add_argument("--force", action="store_true")
            item.add_argument("--dry-run", action="store_true")
        if verb == "replay":
            item.add_argument("--onto", metavar="BRANCH_NAME", help=argparse.SUPPRESS)
        request = tuple((public, "onto_branch" if native == "onto" else native) for public, native in options)
        completion(item, "change." + verb, "cli_change_" + verb, identity_fields("reference") + request)

    patchsets = commands.add_parser("patchset", allow_abbrev=False).add_subparsers(required=True)
    publish = command(patchsets, "publish", BindingCommand(
        ("reference", "summary"),
        (("author_mode", "author_mode"), ("remote_name", "remote_name"))))
    publish.add_argument("reference", type=_task_reference, metavar="TASK_ID")
    publish.add_argument("--summary", required=True)
    publish.add_argument("--author-mode", choices=AUTHOR_MODES)
    publish.add_argument("--remote", dest="remote_name")
    completion(publish, "patchset.publish", "cli_patchset_publish",
               identity_fields("reference", "summary", "author_mode", "remote_name"))
    listing = command(patchsets, "list", BindingCommand(("reference",), (("remote_name", "remote_name"),)))
    listing.add_argument("reference", type=_task_reference, metavar="TASK_ID")
    listing.add_argument("--remote", dest="remote_name")
    completion(listing, "patchset.list", "cli_patchset_list", identity_fields("reference", "remote_name"))
    for verb in ("show", "select", "ci-status", "rerun-ci"):
        operation = verb.replace("-", "_")
        item = command(patchsets, verb, BindingCommand(("patchset_id",), (("remote_name", "remote_name"),)))
        item.add_argument("patchset_id", type=_patchset_reference, metavar="PATCHSET_ID")
        item.add_argument("--remote", dest="remote_name")
        completion(item, "patchset." + verb, "cli_patchset_" + operation, identity_fields("patchset_id", "remote_name"))

    reviews = commands.add_parser("review", allow_abbrev=False).add_subparsers(required=True)
    show = command(reviews, "show", BindingCommand(("reference",), (("remote_name", "remote_name"),)))
    show.add_argument("reference", metavar="TASK_ID")
    show.add_argument("--remote", dest="remote_name")
    team_reviews = reviews.add_parser("team", allow_abbrev=False).add_subparsers(required=True)
    request = command(team_reviews, "request", BindingCommand(
        ("reference", "reviewer_groups"),
        (("patchset_id", "patchset_id"), ("note", "note"), ("remote_name", "remote_name")),
        argument_validators=(("patchset_id", "validate_public_patchset_argument"),)))
    request.add_argument("reference", metavar="TASK_ID")
    request.add_argument("--group", dest="reviewer_groups", action="append", required=True)
    request.add_argument("--patchset", dest="patchset_id")
    request.add_argument("--note")
    request.add_argument("--remote", dest="remote_name")
    for verb in ("approve", "request-changes", "comment", "defer"):
        item = command(team_reviews, verb, BindingCommand(("reference",), (("patchset_id", "patchset_id"), ("reviewer", "reviewer"), ("message", "message"),
             ("remote_name", "remote_name")), argument_validators=(("patchset_id", "validate_public_patchset_argument"),)))
        item.add_argument("reference", metavar="TASK_ID")
        item.add_argument("--patchset", dest="patchset_id")
        item.add_argument("--reviewer")
        item.add_argument("--message")
        item.add_argument("--remote", dest="remote_name")
    task_reviews = reviews.add_parser("task", allow_abbrev=False).add_subparsers(required=True)
    approve = command(task_reviews, "approve", BindingCommand(
        ("reference", "patchset_id", "message"),
        (("remote_name", "remote_name"),),
        argument_validators=(("patchset_id", "validate_review_patchset_selector"),)))
    approve.add_argument("reference", metavar="TASK_ID")
    approve.add_argument("--patchset", dest="patchset_id", required=True)
    approve.add_argument("--message", required=True)
    approve.add_argument("--remote", dest="remote_name")
    for verb in ("request-changes", "comment", "defer"):
        item = command(task_reviews, verb, BindingCommand(
            ("reference",),
            (("patchset_id", "patchset_id"), ("message", "message"), ("remote_name", "remote_name")),
            argument_validators=(("patchset_id", "validate_review_patchset_selector"),)))
        item.add_argument("reference", metavar="TASK_ID")
        item.add_argument("--patchset", dest="patchset_id")
        item.add_argument("--message")
        item.add_argument("--remote", dest="remote_name")
    code_reviews = reviews.add_parser("code", allow_abbrev=False).add_subparsers(required=True)
    submit = command(code_reviews, "submit", BindingCommand(
        ("reference", "patchset_id", "message"),
        (("reviewer", "reviewer"), ("remote_name", "remote_name")),
        argument_validators=(("patchset_id", "validate_public_patchset_argument"),)))
    submit.add_argument("reference", metavar="TASK_ID")
    submit.add_argument("--patchset", dest="patchset_id", required=True)
    submit.add_argument("--message", required=True)
    submit.add_argument("--reviewer")
    submit.add_argument("--remote", dest="remote_name")
    template = command(code_reviews, "template", BindingCommand(options=(("style", "style"),)))
    template.add_argument("--style", choices=("inline", "numbered"), default="numbered")

    attestations = commands.add_parser("attest", allow_abbrev=False).add_subparsers(required=True)
    attest_fields = ("tests", "lint", "security", "license", "author_mode", "model")
    put = command(attestations, "put", BindingCommand(options=(("patchset_id", "patchset_id"), ("remote_name", "remote_name")) +
        tuple((field, field) for field in attest_fields), argument_validators=(("patchset_id", "validate_public_patchset_argument"),)))
    put.add_argument("patchset_id", metavar="PATCHSET_ID")
    for field in attest_fields:
        put.add_argument("--" + field.replace("_", "-"))
    put.add_argument("--remote", dest="remote_name")
    show = command(attestations, "show", BindingCommand(
        ("patchset_id",),
        (("remote_name", "remote_name"),),
        argument_validators=(("patchset_id", "validate_public_patchset_argument"),)))
    show.add_argument("patchset_id", metavar="PATCHSET_ID")
    show.add_argument("--remote", dest="remote_name")
    policies = commands.add_parser("policy", allow_abbrev=False).add_subparsers(required=True)
    for verb in ("eval", "show", "waive"):
        options = (("remote_name", "remote_name"),)
        if verb == "waive":
            options += (("rule_name", "rule_name"), ("reason", "reason"), ("expires_at", "expires_at"))
        item = command(policies, verb, BindingCommand(
            ("patchset_id",),
            options,
            argument_validators=(("patchset_id", "validate_public_patchset_argument"),)))
        item.add_argument("patchset_id", metavar="PATCHSET_ID")
        item.add_argument("--remote", dest="remote_name")
        if verb == "waive":
            item.add_argument("--rule", dest="rule_name", required=True)
            item.add_argument("--reason", required=True)
            item.add_argument("--expires-at")

    stashes = commands.add_parser("stash", allow_abbrev=False).add_subparsers(required=True)
    save = command(stashes, "save", BindingCommand(options=(("message", "message"), ("keep_workspace", "keep_workspace"))))
    save.add_argument("--message")
    save.add_argument("--keep-workspace", action="store_true")
    completion(save, "stash.save", "cli_stash_save", identity_fields("message", "keep_workspace"))
    listing = command(stashes, "list", BindingCommand())
    completion(listing, "stash.list", "cli_stash_list", ())
    for verb in ("show", "apply", "pop", "drop"):
        options = (("force", "force"),) if verb in ("apply", "pop") else ()
        item = command(stashes, verb, BindingCommand(("stash_id",), options))
        item.add_argument("stash_id", metavar="STASH_ID")
        if verb in ("apply", "pop"):
            item.add_argument("--force", action="store_true")
        completion(item, "stash." + verb, "cli_stash_" + verb, identity_fields("stash_id") + options)

    tags = commands.add_parser("tag", allow_abbrev=False).add_subparsers(required=True)
    create = command(tags, "create", BindingCommand(("name", "message"), (("snapshot_id", "snapshot_id"),)))
    create.add_argument("name", metavar="NAME")
    create.add_argument("--message", required=True)
    _compatibility_option(create, "--commit", "--snapshot", dest="snapshot_id", metavar="COMMIT")
    completion(create, "tag.create", "cli_tag_create",
               identity_fields("name", "message") + (("snapshot_id", "commit_id"),))
    listing = command(tags, "list", BindingCommand())
    completion(listing, "tag.list", "cli_tag_list", ())
    for verb in ("show", "delete"):
        item = command(tags, verb, BindingCommand(("name",)))
        item.add_argument("name", metavar="NAME")
        completion(item, "tag." + verb, "cli_tag_" + verb, identity_fields("name"))

    capture_binding = BindingCommand(
        ("reference",),
        (("message", "message"), ("resume_snapshot_id", "resume_snapshot_id")),
        argument_validators=(("reference", "parse_snapshot_authoring_reference"),))

    def capture_options(item: argparse.ArgumentParser, *, reference: bool = True) -> None:
        if reference:
            item.add_argument("reference", metavar="TASK_ID")
        capture = item.add_mutually_exclusive_group()
        capture.add_argument("-m", "--message")
        capture.add_argument("--resume", dest="resume_snapshot_id", metavar="COMMIT_ID")

    commits = commands.add_parser(
        "commit", allow_abbrev=False,
        usage="ait commit [OPTIONS] TASK_ID\n       ait commit COMMAND [ARGS]",
        description="Record a commit or inspect and restore commit history.",
    )
    capture_options(commits, reference=False)
    capture = _ArgumentParser(prog="ait commit", allow_abbrev=False)
    capture.set_defaults(binding=capture_binding)
    capture_options(capture)
    completion(capture, "commit.create", "cli_commit_create",
               (("reference", "task_ref"), ("message", "message"), ("resume_snapshot_id", "resume_commit_id")))
    commits._capture_parser = capture
    snapshots = commits.add_subparsers(prog="ait commit", required=True)
    ancestry = command(snapshots, "ancestry", BindingCommand(("selector",), (("descendants", "descendants"), ("first_parent", "first_parent"),
         ("max_depth", "max_depth"), ("limit", "limit"))))
    ancestry.add_argument("selector", metavar="COMMIT_OR_TAG")
    direction = ancestry.add_mutually_exclusive_group()
    direction.add_argument("--ancestors", action="store_true")
    direction.add_argument("--descendants", action="store_true")
    ancestry.add_argument("--first-parent", action="store_true")
    ancestry.add_argument("--max-depth", type=_positive_usize, default=10000)
    ancestry.add_argument("--limit", type=_positive_usize, default=10000)
    ancestry.add_argument("--all", action="store_true")
    completion(ancestry, "commit.ancestry", "cli_commit_ancestry",
               (("selector", "commit_id"), ("descendants", "descendants"), ("first_parent", "first_parent"),
                ("max_depth", "max_depth"), ("limit", "limit")))
    ancestor = command(snapshots, "is-ancestor", BindingCommand(("older", "newer")))
    ancestor.add_argument("older", metavar="OLDER_COMMIT_OR_TAG")
    ancestor.add_argument("newer", metavar="NEWER_COMMIT_OR_TAG")
    completion(ancestor, "commit.is-ancestor", "cli_commit_is_ancestor",
               (("older", "older_commit_id"), ("newer", "newer_commit_id")))
    base = command(snapshots, "merge-base", BindingCommand(("left", "right"), (("all", "all"),)))
    base.add_argument("left", metavar="LEFT_COMMIT_OR_TAG")
    base.add_argument("right", metavar="RIGHT_COMMIT_OR_TAG")
    base.add_argument("--all", action="store_true")
    completion(base, "commit.merge-base", "cli_commit_merge_base",
               (("left", "left_commit_id"), ("right", "right_commit_id"), ("all", "all")))
    listing = command(snapshots, "list", BindingCommand())
    listing.add_argument("--all", action="store_true")
    completion(listing, "commit.list", "cli_commit_list", (("all", "all"),))
    show = command(snapshots, "show", BindingCommand(("selector",)))
    show.add_argument("selector", metavar="COMMIT_OR_TAG")
    show.add_argument("--files", action="store_true")
    completion(show, "commit.show", "cli_commit_show", (("selector", "commit_id"), ("files", "files")))
    diff = command(snapshots, "diff", BindingCommand())
    diff.add_argument("older", metavar="OLD_COMMIT_OR_TAG")
    diff.add_argument("newer", metavar="NEW_COMMIT_OR_TAG")
    diff.add_argument("--max-bytes", type=_positive_usize)
    completion(diff, "commit.diff", "cli_commit_diff",
               (("older", "old_commit_id"), ("newer", "new_commit_id"), ("max_bytes", "max_bytes")))
    for verb in ("revert", "replay"):
        options = (("force", "force"), ("dry_run", "dry_run"))
        if verb == "replay":
            options += (("onto", "onto"),)
        item = command(snapshots, verb, BindingCommand(("selector",), options))
        item.add_argument("selector", metavar="COMMIT_OR_TAG")
        item.add_argument("--force", action="store_true")
        item.add_argument("--dry-run", action="store_true")
        if verb == "replay":
            item.add_argument("--onto", metavar="BRANCH_NAME", help=argparse.SUPPRESS)
        fields = (("selector", "commit_id"), ("force", "force"), ("dry_run", "dry_run"))
        if verb == "replay":
            fields += (("onto", "onto_branch"),)
            completion(item, "commit.replay", "cli_commit_replay", fields)
        else:
            completion(item, "commit.revert", "cli_commit_revert", fields)
    restore_lines = command(snapshots, "restore-lines", BindingCommand(
        ("snapshot_id", "path"),
        (("line", "line"), ("start_line", "start_line"), ("end_line", "end_line"), ("yes", "yes")),
        requires=(("start_line", "end_line"), ("end_line", "start_line")),
        conflicts=(("line", "end_line"),)))
    restore_lines.add_argument("snapshot_id", metavar="COMMIT_ID")
    restore_lines.add_argument("path", metavar="PATH")
    selection = restore_lines.add_mutually_exclusive_group(required=True)
    selection.add_argument("--line", type=_positive_usize)
    selection.add_argument("--start", dest="start_line", type=_positive_usize)
    restore_lines.add_argument("--end", dest="end_line", type=_positive_usize)
    restore_lines.add_argument("--yes", action="store_true")
    completion(restore_lines, "commit.restore-lines", "cli_commit_restore_lines",
               (("snapshot_id", "commit_id"), ("path", "path"), ("line", "line"),
                ("start_line", "start_line"), ("end_line", "end_line"), ("yes", "apply")))
    # Keep compatibility inputs out of the parent choice list. The chooser
    # still resolves them through its registered parsers.
    commands.metavar = "{" + ",".join(commands.choices) + "}"
    commands.choices["line"] = line
    legacy = commands.add_parser("snapshot", prog="ait commit", allow_abbrev=False)
    legacy._help_target = commits
    legacy_snapshots = legacy.add_subparsers(required=True, metavar="COMMAND")
    legacy_snapshots.choices.update(snapshots.choices)
    legacy_snapshots.choices["create"] = capture
    return parser


def _exit_value(result: Any, function: str) -> int:
    if not isinstance(result, int) or isinstance(result, bool) or not 0 <= result <= 255:
        raise NativeProtocolError(f"native {function} did not return an exit code")
    return result


def _write(result: dict[str, Any], stream: TextIO, *, serialized: str | None = None) -> None:
    stream.write((encode(result) if serialized is None else serialized) + "\n")


def _render_completion(completion: Any, command: str, stdout: TextIO, runtime: NativeRuntime) -> int:
    if not isinstance(completion, dict) or not {"result", "exit_code"} <= completion.keys():
        raise NativeProtocolError("native CLI operation did not return result and exit_code")
    result = completion["result"]
    read_result_data(result, contract=RESULT_CONTRACT, command=command)
    exit_code = _exit_value(completion["exit_code"], command)
    try:
        serialized = runtime.call("encode_json", result, pretty=False)
        if not isinstance(serialized, str) or not serialized or "\n" in serialized:
            raise NativeProtocolError("native encode_json did not return one compact JSON document")
    except (NativeBridgeError, RuntimeError, ValueError, OSError, TypeError):
        _output_failure(command)
        serialized = encode(result)
    try:
        _write(result, stdout, serialized=serialized)
    except OSError:
        # The stream may already contain a prefix. Preserve the closeout exit.
        _output_failure(command)
    return exit_code


def _route(parser: _ArgumentParser, arguments: Sequence[str]) -> tuple[_ArgumentParser, int]:
    index = 0
    while index < len(arguments):
        child = parser._help_commands.get(arguments[index])
        if child is None or arguments[index] == "help":
            break
        parser = child
        index += 1
    return parser, index


def _retired_option(parser: _ArgumentParser, arguments: Sequence[str], start: int) -> tuple[str, list[str]] | None:
    syntax = parser._capture_parser or parser
    if syntax._help_commands and start < len(arguments) and not arguments[start].startswith("-"):
        return None
    command = parser.command_path if start and arguments[0] == "snapshot" else arguments[:start]
    corrected = ["ait", *command]
    retired = None
    for index in range(start, len(arguments)):
        token = arguments[index]
        if token == "--" or (parser.command_path == ("current-source-cache", "run-cli") and not token.startswith("-")):
            corrected.extend(arguments[index:])
            break
        if retired is None and token in {"-h", "--help", "-V", "--version"}:
            return None
        name = token.partition("=")[0]
        if name in REMOVED_OPTIONS:
            if retired is None:
                retired = name
        elif retired is None and name.startswith("--") and name not in syntax._option_string_actions:
            return None
        else:
            corrected.append(token)
    return (retired, corrected) if retired is not None else None


def _validate_control_prefix(parser: _ArgumentParser, arguments: Sequence[str]) -> None:
    prefix = []
    current = parser
    for argument in arguments:
        if argument == "--":
            return
        if argument in {"-h", "--help", "-V", "--version"} or (
            argument == "help" and "help" in current._help_commands
        ):
            break
        if current._capture_parser is not None and argument not in current._help_commands:
            current = current._capture_parser
        current = current._help_commands.get(argument, current)
        prefix.append(argument)
    else:
        return
    if not prefix:
        return

    # Parse only earlier tokens. Required values may be absent for help, while
    # unknown arguments and malformed provided values still precede the control.
    required = []
    pending = [parser]
    seen = set()
    while pending:
        current = pending.pop()
        if current in seen:
            continue
        seen.add(current)
        if current._capture_parser is not None:
            pending.append(current._capture_parser)
        for action in current._actions:
            if isinstance(action, argparse._SubParsersAction):
                pending.extend(action.choices.values())
            if action.required:
                required.append(action)
        required.extend(group for group in current._mutually_exclusive_groups if group.required)
    for item in required:
        item.required = False
    for current in seen:
        current._parsing_control_prefix = True
    try:
        _, extras = parser.parse_known_args(prefix)
    except _ControlRequest:
        return
    finally:
        for item in required:
            item.required = True
        for current in seen:
            current._parsing_control_prefix = False
    if extras:
        parser.error("unrecognized arguments: " + " ".join(extras))


def _validate_arguments(parser: _ArgumentParser, args: argparse.Namespace) -> None:
    for name, required in args.binding.requires:
        if _provided(getattr(args, name)) and not _provided(getattr(args, required)):
            raise _UsageFailure(parser.command_path, "missing_argument",
                                f"{_option_label(name)} requires {_option_label(required)}")
    for name, required in args.binding.requires_any:
        if _provided(getattr(args, name)) and not any(_provided(getattr(args, field)) for field in required):
            required_labels = " or ".join(_option_label(field) for field in required)
            raise _UsageFailure(parser.command_path, "missing_argument",
                                f"{_option_label(name)} requires {required_labels}")
    for left, right in args.binding.conflicts:
        if _provided(getattr(args, left)) and _provided(getattr(args, right)):
            raise _UsageFailure(parser.command_path, "conflicting_arguments",
                                f"{_option_label(left)} conflicts with {_option_label(right)}")


def _validate_native_arguments(parser: _ArgumentParser, args: argparse.Namespace,
                               runtime: NativeRuntime) -> None:
    for name, validator in args.binding.argument_validators:
        value = getattr(args, name)
        if value is None:
            continue
        try:
            validated = runtime.call(validator, value)
        except ValueError:
            message = ("commit requires a Task ID or Task/Change reference"
                       if validator == "parse_snapshot_authoring_reference"
                       else f"Invalid value for {_option_label(name)}. Use a public TASK_ID/P-## Patchset reference.")
            raise _UsageFailure(parser.command_path, "invalid_value", message) from None
        if not isinstance(validated, str):
            raise NativeProtocolError(f"native {validator} did not return a parsed argument")
        setattr(args, name, validated)


def _run_operation(parser: _ArgumentParser, args: argparse.Namespace, runtime: NativeRuntime) -> int:
    binding = args.completion_binding
    command = args.operation
    export = binding.export if binding else "cli_" + command.replace(".", "_").replace("-", "_")
    try:
        runtime.resolve_callable(export)
        runtime.resolve_callable("encode_json")
        _validate_native_arguments(parser, args, runtime)
        root = str(Path.cwd())
    except (NativeBridgeError, OSError) as error:
        message = str(error) if isinstance(error, NativeBridgeError) else "The working directory is unavailable."
        _write(binding_error(command, message), sys.stdout)
        return 1

    try:
        completion = (binding.invoke(args, runtime, root) if binding
                      else args.binding.invoke(export, args, runtime, root))
    except (NativeBridgeError, RuntimeError, ValueError, OSError, TypeError):
        _write(binding_error(command, "The native operation did not return a completion.", entered=True), sys.stdout)
        return 1

    try:
        return _render_completion(completion, command, sys.stdout, runtime)
    except (NativeBridgeError, RuntimeError, ValueError, TypeError):
        _write(binding_error(command, "The native operation returned an invalid completion.", entered=True), sys.stdout)
        return 1


def _output_failure(command: str) -> None:
    sys.stderr.write(encode({
        "contract": "ait-cli-event/v1", "command": command, "level": "error",
        "phase": "output", "message": "The CLI could not emit the native completion.",
    }) + "\n")


def _control(request: _ControlRequest) -> int:
    try:
        controls = metadata()["controls"]
    except MetadataUnavailable as error:
        _write(metadata_error(request.name, str(error)), sys.stdout)
        return 1
    completion = (controls["version"] if request.name == "version"
                  else controls["help"].get(".".join(request.path)))
    if completion is None:
        raise _UsageFailure(request.path, "unknown_command", "Unrecognized help target.")
    _write(completion["result"], sys.stdout)
    return completion["exit_code"]


def _main(arguments: Sequence[str]) -> int:
    parser = build_parser()
    target, consumed = _route(parser, arguments)
    path = target.command_path
    removed = _retired_option(target, arguments, consumed)
    if removed is not None:
        option, corrected = removed
        result = usage_result("removed_output_option", path,
                              "AIT emits one compact JSON result. Remove the retired output option and invoke the command explicitly.",
                              argument=option, corrected=corrected)
        _write(result, sys.stdout)
        return 2
    try:
        _validate_control_prefix(parser, arguments)
        args = parser.parse_args(arguments)
        if hasattr(args, "_implicit_help"):
            return _control(args._implicit_help)
    except _ControlRequest as request:
        return _control(request)
    except _UsageFailure as error:
        if error.kind == "unknown_option":
            raise _UsageFailure(path, error.kind, error.message, error.argument) from None
        raise
    if args.operation == "current-source-cache.run-cli":
        raise _UsageFailure(path, "unavailable_frontend_operation",
                            "This operation requires the native AIT executable.")
    _validate_arguments(target, args)
    return _run_operation(target, args, NativeRuntime())


def main(argv: Sequence[str] | None = None) -> int:
    arguments = sys.argv[1:] if argv is None else argv
    try:
        try:
            return _main(arguments)
        except _UsageFailure as error:
            _write(usage_result(error.kind, error.path, error.message, argument=error.argument), sys.stdout)
            return 2
    except MetadataUnavailable as error:
        _write(metadata_error(None, str(error)), sys.stdout)
        return 1
