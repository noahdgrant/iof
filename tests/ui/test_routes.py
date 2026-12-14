"""The web UI can do everything the operator API can (design/ui.md, "Keeping the UI whole")."""
import routes


def test_every_route_that_changes_something_has_a_tested_action_or_a_reason():
    assert routes.changing() - routes.tested() - set(routes.WITHOUT_AN_ACTION) == set()


def test_no_test_or_reason_names_a_route_that_is_gone():
    assert (routes.tested() | set(routes.WITHOUT_AN_ACTION)) - routes.changing() == set()


def test_no_route_with_a_tested_action_has_a_reason_for_none():
    assert routes.tested() & set(routes.WITHOUT_AN_ACTION) == set()


def test_a_route_is_answered_by_its_own_requests_alone():
    route = "PUT /v1/flags/{name}/disable"
    assert routes.answers(route, "PUT", "/api/v1/flags/new%2Fui/disable")
    assert not routes.answers(route, "DELETE", "/api/v1/flags/new-ui/disable")
    assert not routes.answers(route, "PUT", "/api/v1/flags/new-ui/settings/all")
    assert not routes.answers(route, "PUT", "/api/v1/flags/new-ui/disable/more")
