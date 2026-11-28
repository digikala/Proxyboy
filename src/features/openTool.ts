import { useUi } from '../store/ui';
import type { RuleTool } from './tools';

/** Opens a tool's screen, at one of its rules when given. Apart from `tools.ts`, which stays free of the store. */
export function openTool(tool: RuleTool, ruleId?: string | null): void {
  useUi.getState().openToolView(tool, { ruleId });
}
