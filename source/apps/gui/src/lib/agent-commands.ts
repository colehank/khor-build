export type AgentCommand = {name: string; description: string; input?: {hint: string}};

export function agentCommands(value: unknown): AgentCommand[] {
  if (!Array.isArray(value)) return [];
  const names = new Set<string>();
  return value.flatMap(command => {
    if (!command || (command.type!==undefined&&command.type!=='command') || typeof command.name !== 'string' || !/^[^\s/]+$/.test(command.name) || names.has(command.name)) return [];
    names.add(command.name);
    return [{name: command.name, description: typeof command.description === 'string' ? command.description : '',
      ...(typeof command.input?.hint === 'string' ? {input: {hint: command.input.hint}} : {})}];
  });
}
export function agentCommandUpdate(value: unknown): AgentCommand[] | null {
  const update = value as {sessionUpdate?: unknown; availableCommands?: unknown} | null;
  return update?.sessionUpdate === 'available_commands_update' ? agentCommands(update.availableCommands) : null;
}

/** Codex publishes `$skill` names in the same list as unprefixed slash commands. */
export function agentCommandText(name: string): string {
  return name.startsWith('$') ? name : `/${name}`;
}

function commandWord(text: string, start: number, end: number) {
  if (start !== end || start < 0 || start > text.length) return null;
  const match = /(?:^|\s)([$\/]\S*)$/u.exec(text.slice(0, start));
  if (!match) return null;
  const query = match[1], from = start - query.length;
  // Slash commands own the first word. Skill references may occur in prose.
  if (query[0] === '/' && (from !== 0 || /\s/u.test(text))) return null;
  const to = start + /^\S*/u.exec(text.slice(start))![0].length;
  return {query, from, to};
}

export function matchingAgentCommands(commands: AgentCommand[], text: string, start = text.length, end = start): AgentCommand[] {
  const word = commandWord(text, start, end);
  return word ? commands.filter(command => agentCommandText(command.name).toLowerCase().startsWith(word.query.toLowerCase())) : [];
}

export function completeAgentCommand(text: string, name: string, start = text.length, end = start): {text: string; cursor: number} | null {
  const word = commandWord(text, start, end), invocation = agentCommandText(name);
  if (!word || !invocation.toLowerCase().startsWith(word.query.toLowerCase())) return null;
  const suffix = text.slice(word.to), space = /^\s/u.test(suffix) ? '' : ' ';
  return {text: text.slice(0, word.from) + invocation + space + suffix, cursor: word.from + invocation.length + 1};
}
