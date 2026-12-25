import {
  groups,
  refreshGroups,
  selectGroupNode,
  serviceStatus,
  testAllGroupNodes,
  testGroupNodes,
  testSingleNodeDelay,
  unfixGroupNode,
} from "../store";
import {
  CapabilityError,
  type HandlerResult,
  type JsonObj,
  type PreflightDraft,
  optTrimmedString,
  reqString,
} from "./helpers";

export function preflightProxyGroupTool(tool: string, args: JsonObj, ctx: PreflightDraft): boolean {
  switch (tool) {
    case "list_proxy_groups":
      return true;
    case "select_proxy": {
      const group = reqString(args, "group");
      const node = reqString(args, "node");
      ctx.mutating = true;
      ctx.wouldChange.push(`select "${node}" in group "${group}"`);
      if (serviceStatus() !== "running") {
        ctx.warnings.push("服务当前未运行，切换节点需要内核处于运行状态。");
      }
      return true;
    }
    case "unfix_proxy": {
      const group = reqString(args, "group");
      ctx.mutating = true;
      ctx.wouldChange.push(`unfix selection in group "${group}"`);
      return true;
    }
    case "test_proxy_delay": {
      if (serviceStatus() !== "running") {
        ctx.warnings.push("服务当前未运行，无法执行节点延迟测试。");
      }
      return true;
    }
    default:
      return false;
  }
}

export async function dispatchProxyGroupTool(tool: string, args: JsonObj): Promise<HandlerResult> {
  switch (tool) {
    case "list_proxy_groups": {
      if (serviceStatus() === "running") {
        await refreshGroups();
      }
      return {
        handled: true,
        value: {
          serviceStatus: serviceStatus(),
          groups: groups().map((g) => ({
            name: g.name,
            type: g.type,
            now: g.now,
            fixed: g.fixed ?? null,
            selectable: g.selectable,
            canFix: g.canFix ?? false,
            nodes: g.nodes.map((n) => ({
              name: n.name,
              type: n.type,
              delay: n.delay,
              udp: n.udp,
            })),
          })),
        },
      };
    }

    case "select_proxy": {
      const groupName = reqString(args, "group");
      const nodeName = reqString(args, "node");
      if (serviceStatus() !== "running") {
        throw new CapabilityError(409, "service_not_running", "服务未运行，无法切换节点");
      }
      await selectGroupNode(groupName, nodeName);
      const updated = groups().find((g) => g.name === groupName);
      return {
        handled: true,
        value: { group: groupName, now: updated?.now ?? nodeName },
      };
    }

    case "unfix_proxy": {
      const groupName = reqString(args, "group");
      if (serviceStatus() !== "running") {
        throw new CapabilityError(409, "service_not_running", "服务未运行，无法取消固定节点");
      }
      await unfixGroupNode(groupName);
      return { handled: true, value: { group: groupName, ok: true } };
    }

    case "test_proxy_delay": {
      if (serviceStatus() !== "running") {
        throw new CapabilityError(409, "service_not_running", "服务未运行，无法执行延迟测试");
      }
      const groupName = optTrimmedString(args, "group");
      const nodeName = optTrimmedString(args, "node");
      if (groupName && nodeName) {
        await testSingleNodeDelay(groupName, nodeName);
      } else if (groupName) {
        await testGroupNodes(groupName);
      } else {
        await testAllGroupNodes();
      }
      return {
        handled: true,
        value: {
          groups: groups().map((g) => ({
            name: g.name,
            now: g.now,
            nodes: g.nodes.map((n) => ({ name: n.name, delay: n.delay })),
          })),
        },
      };
    }

    default:
      return { handled: false };
  }
}
