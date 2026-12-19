"""The operator API's routes that change something, and the tests that make each change in the
web application. A test says which with the mark `changes`, as in
`@pytest.mark.changes("PUT /v1/flags/{name}/disable")`, and conftest.py holds it to that."""
import importlib
import json
import pathlib
import re

from server import REPOSITORY

# The routes no action of the web application calls, and why.
WITHOUT_AN_ACTION = {
    "POST /v1/flags/{name}/preview": "changes nothing: it counts the devices a change would turn on and off",
    "POST /v1/import/preview": "changes nothing: it lists what an import would change",
    "POST /v1/import/preview/counts": "changes nothing: it counts the devices an import would reach",
    "PUT /v1/groups/{group}/devices": "the application adds devices to a group and removes them; replacing them all is for scripts",
    "POST /v1/flag-templates/{name}/preview": "changes nothing: it counts the devices a flag from the template would turn on",
    "POST /v1/flag-limits/narrowing/preview": "changes nothing: it counts the devices narrowing many flags would turn off",
    "POST /v1/flag-batches": "the application creates one flag at a time; many at once is for a firmware's CI, through iof flag sync",
    "POST /v1/flag-settings/preview": "changes nothing: it counts the devices giving many flags one setting would turn on and off",
    "POST /v1/standing-exclusions/{group}/preview": "changes nothing: it counts the devices adding or removing a standing exclusion would turn off or on",
    "PUT /v1/flag-templates/{name}/attachments/{plugin}/{attachment}": "the application saves a template whole, its attachments with it; one attachment at a time is for iof and the MCP server",
    "DELETE /v1/flag-templates/{name}/attachments/{plugin}/{attachment}": "the application saves a template whole, its attachments with it; one attachment at a time is for iof and the MCP server",
}


def changing():
    """Each route of the operator API's OpenAPI document that is no read."""
    document = json.loads((REPOSITORY / "server/iof-server/openapi.json").read_text())
    return {
        f"{method.upper()} {path}" for path, item in document["paths"].items() for method in item if method != "get"
    }


def marked(test):
    """The routes the mark `changes` of the function `test` names."""
    return [route for mark in getattr(test, "pytestmark", []) if mark.name == "changes" for route in mark.args]


def tested():
    """The routes the tests of every file here are marked with."""
    files = sorted(pathlib.Path(__file__).parent.glob("test_*.py"))
    tests = [
        test
        for file in files
        for name, test in vars(importlib.import_module(file.stem)).items()
        if name.startswith("test_")
    ]
    return {route for test in tests for route in marked(test)}


def answers(route, method, path):
    """Whether the web application's request of `method` to `path` is one of `route`."""
    asked, template = route.split(" ")
    pattern = re.sub(r"\\\{[^{}]*\\\}", "[^/]+", re.escape(f"/api{template}"))
    return method == asked and re.fullmatch(pattern, path) is not None
