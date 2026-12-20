export interface TemplateVariable {
  name: string;
  defaultValue: string;
}

const TEMPLATE_VAR_REGEX = /\{\{\s*([a-zA-Z0-9_\- ]+?)(?:\s*=\s*([^}]*))?\s*\}\}/g;

/**
 * Extracts unique `{{variable}}` and `{{variable=default}}` placeholders in order of appearance.
 */
export function extractTemplateVars(text: string): TemplateVariable[] {
  const seen = new Set<string>();
  const vars: TemplateVariable[] = [];
  for (const match of text.matchAll(TEMPLATE_VAR_REGEX)) {
    const name = match[1].trim();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    vars.push({
      name,
      defaultValue: (match[2] ?? "").trim(),
    });
  }
  return vars;
}

/**
 * Resolves `{{variable}}` and `{{variable=default}}` placeholders with user-supplied values.
 */
export function fillTemplateVars(
  text: string,
  values: Record<string, string>
): string {
  return text.replace(TEMPLATE_VAR_REGEX, (_full, rawName: string, rawDef?: string) => {
    const name = rawName.trim();
    const provided = values[name];
    if (provided !== undefined && provided.trim().length > 0) {
      return provided.trim();
    }
    if (rawDef !== undefined && rawDef.trim().length > 0) {
      return rawDef.trim();
    }
    return `{{${name}}}`;
  });
}
