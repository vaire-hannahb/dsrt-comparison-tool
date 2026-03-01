"""
Parser for dsrt-report/v0 format.

Turns the text output of a dsrt engine into a structured Report object
suitable for comparison.
"""

from __future__ import annotations

from dataclasses import dataclass, field


@dataclass
class Violation:
    rule: str
    element: str
    reason: str
    detail: str  # everything after the reason, for human display

    @property
    def key(self) -> tuple[str, str]:
        """Machine-comparable identity: (RULE, element)."""
        return (self.rule, self.element)


@dataclass
class StateRecord:
    index: int
    values: list[str]
    violations: list[Violation] = field(default_factory=list)


@dataclass
class Report:
    schema: str
    circuit: str
    engine: str
    nodes: list[str]
    states: list[StateRecord]
    summary: dict[str, str]         # raw key=value pairs from summary line
    bench: dict[str, int] | None    # sim_ns, check_ns — or None


class ParseError(Exception):
    pass


def parse_report(text: str) -> Report:
    """Parse a dsrt-report/v0 report from text."""
    schema = None
    circuit = None
    engine = None
    nodes = None
    states: list[StateRecord] = []
    summary: dict[str, str] = {}
    bench: dict[str, int] | None = None

    for line in text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue

        if stripped.startswith("schema "):
            schema = stripped.split(None, 1)[1]
            if schema != "dsrt-report/v0":
                raise ParseError(f"unknown schema: {schema}")

        elif stripped.startswith("circuit: "):
            circuit = stripped.split(": ", 1)[1]

        elif stripped.startswith("engine: "):
            engine = stripped.split(": ", 1)[1]

        elif stripped.startswith("nodes: "):
            nodes = stripped.split(": ", 1)[1].split()

        elif stripped.startswith("state "):
            parts = stripped.split()
            idx = int(parts[1])
            vals = parts[2:]
            states.append(StateRecord(index=idx, values=vals))

        elif stripped.startswith("violation "):
            parts = stripped.split()
            rule = parts[1]
            element = parts[2]
            reason = parts[3] if len(parts) > 3 else ""
            detail = " ".join(parts[4:]) if len(parts) > 4 else ""
            v = Violation(rule=rule, element=element, reason=reason, detail=detail)
            if not states:
                raise ParseError("violation before any state line")
            states[-1].violations.append(v)

        elif stripped.startswith("summary: "):
            for pair in stripped.split(None)[1:]:
                k, _, v = pair.partition("=")
                summary[k] = v

        elif stripped.startswith("bench: "):
            bench = {}
            for pair in stripped.split(None)[1:]:
                k, _, v = pair.partition("=")
                bench[k] = int(v)

    if schema is None:
        raise ParseError("missing schema line")
    if circuit is None:
        raise ParseError("missing circuit line")
    if engine is None:
        raise ParseError("missing engine line")
    if nodes is None:
        raise ParseError("missing nodes line")

    return Report(
        schema=schema,
        circuit=circuit,
        engine=engine,
        nodes=nodes,
        states=states,
        summary=summary,
        bench=bench,
    )
