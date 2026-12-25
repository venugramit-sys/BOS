/**
 * Conditional Formatting Engine for Worksheet
 * Supports Data Bars, Color Scale Heatmaps, and Rule-Based Value Highlighting.
 */

/**
 * Computes Data Bar dimensions and tone for numeric grid cells.
 * @param {number} value
 * @param {number} min
 * @param {number} max
 * @param {string} [positiveColor="rgba(99, 102, 241, 0.18)"]
 * @param {string} [negativeColor="rgba(239, 68, 68, 0.18)"]
 */
export function computeDataBar(
  value,
  min,
  max,
  positiveColor = "rgba(99, 102, 241, 0.18)",
  negativeColor = "rgba(239, 68, 68, 0.18)"
) {
  if (value == null || !Number.isFinite(value) || min === max) return null;
  const num = Number(value);

  // If all positive
  if (min >= 0) {
    const pct = Math.max(0, Math.min(100, Math.round(((num - min) / (max - min)) * 100)));
    return {
      style: `width: ${pct}%; left: 0; background-color: ${positiveColor};`,
      isNegative: false
    };
  }

  // If mixed negative and positive, axis is at 0
  const totalRange = max - min;
  const zeroPos = Math.round((Math.abs(min) / totalRange) * 100);

  if (num >= 0) {
    const pct = Math.min(100 - zeroPos, Math.round((num / totalRange) * 100));
    return {
      style: `left: ${zeroPos}%; width: ${pct}%; background-color: ${positiveColor};`,
      isNegative: false
    };
  } else {
    const pct = Math.min(zeroPos, Math.round((Math.abs(num) / totalRange) * 100));
    return {
      style: `right: ${100 - zeroPos}%; width: ${pct}%; background-color: ${negativeColor};`,
      isNegative: true
    };
  }
}

/**
 * Computes interpolated Color Scale RGB for heatmaps.
 * @param {number} value
 * @param {number} min
 * @param {number} max
 * @param {[number, number, number]} [minRgb=[244, 63, 94]]
 * @param {[number, number, number]} [midRgb=[251, 191, 36]]
 * @param {[number, number, number]} [maxRgb=[34, 197, 94]]
 */
export function computeColorScale(
  value,
  min,
  max,
  minRgb = [244, 63, 94],
  midRgb = [251, 191, 36],
  maxRgb = [34, 197, 94]
) {
  if (value == null || !Number.isFinite(value) || min >= max) return "";
  const num = Math.max(min, Math.min(max, Number(value)));
  const ratio = (num - min) / (max - min);

  let r, g, b;
  if (ratio <= 0.5) {
    const local = ratio / 0.5;
    r = Math.round(minRgb[0] + (midRgb[0] - minRgb[0]) * local);
    g = Math.round(minRgb[1] + (midRgb[1] - minRgb[1]) * local);
    b = Math.round(minRgb[2] + (midRgb[2] - minRgb[2]) * local);
  } else {
    const local = (ratio - 0.5) / 0.5;
    r = Math.round(midRgb[0] + (maxRgb[0] - midRgb[0]) * local);
    g = Math.round(midRgb[1] + (maxRgb[1] - midRgb[1]) * local);
    b = Math.round(midRgb[2] + (maxRgb[2] - midRgb[2]) * local);
  }

  return `rgba(${r}, ${g}, ${b}, 0.15)`;
}

/**
 * Evaluates custom conditional cell formatting rules.
 * @param {unknown} value
 * @param {Array<{ op: string, val?: any, className?: string, style?: string }>} rules
 */
export function evaluateCellRules(value, rules) {
  if (!Array.isArray(rules) || rules.length === 0) return null;
  const num = typeof value === "number" ? value : Number(value);
  const isNum = Number.isFinite(num) && value !== "" && value != null;
  const str = String(value ?? "").toLowerCase();

  for (const rule of rules) {
    let matched = false;
    const ruleVal = rule.val;
    const ruleNum = Number(ruleVal);

    switch (rule.op) {
      case "greater_than":
      case ">":
        matched = isNum && num > ruleNum;
        break;
      case "greater_equal":
      case ">=":
        matched = isNum && num >= ruleNum;
        break;
      case "less_than":
      case "<":
        matched = isNum && num < ruleNum;
        break;
      case "less_equal":
      case "<=":
        matched = isNum && num <= ruleNum;
        break;
      case "equals":
      case "=":
        matched = String(value) === String(ruleVal);
        break;
      case "not_equals":
      case "!=":
        matched = String(value) !== String(ruleVal);
        break;
      case "contains":
        matched = str.includes(String(ruleVal || "").toLowerCase());
        break;
      case "is_blank":
        matched = value === "" || value == null;
        break;
      case "is_not_blank":
        matched = value !== "" && value != null;
        break;
    }

    if (matched) {
      return {
        className: rule.className || "",
        style: rule.style || ""
      };
    }
  }

  return null;
}
