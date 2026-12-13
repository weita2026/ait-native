// Language-specific access to help derived from the selected Core inventory.
import { TERMINAL_HELP } from "./terminal-generated.js";

export function terminalHelp(name, long = true) {
  return TERMINAL_HELP[name]?.[long ? 1 : 0];
}

export function terminalHelpPaths() {
  return Object.keys(TERMINAL_HELP).filter((name) => name !== "help" && !name.endsWith(" help"));
}
