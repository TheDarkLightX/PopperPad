import pytest

from popperpad.cas import ContentAddressedStore
from popperpad.refs import Ref, ValidationError, is_ref
from popperpad.validate import validate_object

GOOD = "sha256:" + "ab" * 32
NEAR_MISSES = [GOOD + "\n", "\n" + GOOD, GOOD + " ", GOOD + "\r\n", GOOD.upper(), GOOD[:-1], GOOD + "0"]


@pytest.mark.parametrize("value", NEAR_MISSES)
def test_a_reference_is_the_whole_string(value):
    assert is_ref(GOOD)
    assert not is_ref(value)
    with pytest.raises(ValidationError, match="invalid ref"):
        Ref(value)


@pytest.mark.parametrize("value", NEAR_MISSES)
def test_the_store_refuses_near_miss_references(tmp_path, value):
    store = ContentAddressedStore(root=tmp_path)
    with pytest.raises(ValidationError, match="invalid ref"):
        store.get_bytes(value)


def test_a_tag_may_not_end_with_a_newline():
    hypothesis = {
        "schema": "popperpad/hypothesis/v1",
        "hypothesis_id": "h",
        "title": "t",
        "kind": "other",
        "statement": {"lang": "en", "body": "b"},
        "tags": ["fine"],
        "check_recipe_refs": [GOOD],
    }
    validate_object(hypothesis)
    with pytest.raises(ValidationError, match="invalid tag"):
        validate_object({**hypothesis, "tags": ["fine\n"]})
