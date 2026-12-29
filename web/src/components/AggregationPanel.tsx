import { useMemo, useState } from "react";
import { ArrowDown, ArrowUp, BarChart3 } from "lucide-react";
import type { AggregationTable } from "../lib/types";

interface AggregationPanelProps {
  aggregation: AggregationTable;
}

export function AggregationPanel({ aggregation }: AggregationPanelProps) {
  const [sortCol, setSortCol] = useState<number>(
    Math.max(0, aggregation.columns.length - 1)
  );
  const [sortDesc, setSortDesc] = useState(true);

  const colMax = useMemo(() => {
    const maxes = aggregation.columns.map(() => 0);
    for (const row of aggregation.rows) {
      row.forEach((cell, idx) => {
        if (typeof cell === "number" && cell > maxes[idx]) {
          maxes[idx] = cell;
        }
      });
    }
    return maxes;
  }, [aggregation]);

  const sortedRows = useMemo(() => {
    const copy = [...aggregation.rows];
    copy.sort((a, b) => {
      const av = a[sortCol];
      const bv = b[sortCol];
      let cmp = 0;
      if (typeof av === "number" && typeof bv === "number") {
        cmp = av - bv;
      } else {
        cmp = String(av ?? "").localeCompare(String(bv ?? ""));
      }
      return sortDesc ? -cmp : cmp;
    });
    return copy;
  }, [aggregation.rows, sortCol, sortDesc]);

  const toggleSort = (idx: number) => {
    if (sortCol === idx) {
      setSortDesc((d) => !d);
    } else {
      setSortCol(idx);
      setSortDesc(true);
    }
  };

  return (
    <section className="border-b border-[#1F2738] bg-[#0C1018] px-3.5 py-2">
      <div className="mb-1.5 flex items-center gap-1.5 text-[11px] font-medium text-amber-300">
        <BarChart3 className="h-3.5 w-3.5" />
        Pipeline Aggregation ({sortedRows.length} groups)
      </div>
      <div className="max-h-40 overflow-auto rounded border border-[#1E2637] bg-[#080A0F]">
        <table className="w-full border-collapse text-left font-mono text-xs tabular-nums">
          <thead className="sticky top-0 bg-[#101521] text-[10px] uppercase tracking-wider text-slate-400">
            <tr>
              {aggregation.columns.map((col, idx) => (
                <th
                  key={col}
                  onClick={() => toggleSort(idx)}
                  className="cursor-pointer border-b border-[#1E2637] px-2.5 py-1.5 font-medium hover:text-slate-100"
                >
                  <span className="inline-flex items-center gap-1">
                    {col}
                    {sortCol === idx &&
                      (sortDesc ? (
                        <ArrowDown className="h-3 w-3 text-sky-400" />
                      ) : (
                        <ArrowUp className="h-3 w-3 text-sky-400" />
                      ))}
                  </span>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {sortedRows.map((row, rIdx) => (
              <tr
                key={rIdx}
                className="border-b border-[#141A26] last:border-b-0 hover:bg-[#121826]"
              >
                {row.map((cell, cIdx) => {
                  const isNum = typeof cell === "number";
                  const maxVal = colMax[cIdx] || 1;
                  const pct = isNum ? Math.min(100, (cell / maxVal) * 100) : 0;
                  return (
                    <td key={cIdx} className="relative px-2.5 py-1.5">
                      {isNum && maxVal > 0 && (
                        <span
                          className="pointer-events-none absolute inset-y-0.5 left-1 rounded-xs bg-sky-500/12"
                          style={{ width: `calc(${pct.toFixed(1)}% - 8px)` }}
                        />
                      )}
                      <span
                        className={`relative ${
                          isNum ? "text-slate-100" : "font-medium text-sky-300"
                        }`}
                      >
                        {isNum ? Number(cell.toFixed(2)).toLocaleString() : String(cell)}
                      </span>
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
