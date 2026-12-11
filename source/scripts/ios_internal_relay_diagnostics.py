"""Sign and upload the pinned iOS relay diagnostic to the existing solo group."""
import json
import mmap
import os
from pathlib import Path
import sys
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from apple_api import AppleClient
from apple_release import archive_ios, export_ios, package_ios
from release_manifest import source_sha, version

BUILD = "1053.1.7"
GROUP_NAME = "khor-test"
ROOT = Path("ios")


def all_resources(client, path):
    result = client.get(path, limit=200)
    if result.get("links", {}).get("next"):
        raise ValueError("Unexpected pagination while checking the testing audience")
    return result["data"]


def solo_audience(client):
    groups = all_resources(client, f"apps/{client.app_id()}/betaGroups")
    internal = [group for group in groups if group["attributes"]["isInternalGroup"]]
    if len(internal) != 1 or internal[0]["attributes"]["name"] != GROUP_NAME:
        raise ValueError("Expected exactly the verified Khor internal group")
    group_id = internal[0]["id"]
    testers = all_resources(client, f"betaGroups/{group_id}/relationships/betaTesters")
    if len(testers) != 1:
        raise ValueError("Expected exactly one internal tester")
    automatic = internal[0]["attributes"].get("hasAccessToAllBuilds") is True
    return group_id, testers[0]["id"], automatic


def group_ids(client, build_id, group_id):
    try:
        groups = {group["id"] for group in all_resources(client, f"builds/{build_id}/relationships/betaGroups")}
        if groups:
            return groups
    except HTTPError as error:
        if error.code != 403:
            raise
    # An Internal Only build can only belong to internal groups. The group
    # relationship can show the build even when the build relationship is empty.
    builds = all_resources(client, f"betaGroups/{group_id}/relationships/builds")
    return {group_id} if any(build["id"] == build_id for build in builds) else set()


def add_relationship(client, path, resource_type, resource_id):
    url = f"https://api.appstoreconnect.apple.com/v1/{path}"
    data = json.dumps({"data": [{"type": resource_type, "id": resource_id}]}).encode()
    headers = {"Authorization": "Bearer " + client.token(), "Content-Type": "application/json"}
    with urlopen(Request(url, data=data, headers=headers), timeout=45):
        pass


def attach_group(client, build_id, group_id):
    try:
        add_relationship(client, f"betaGroups/{group_id}/relationships/builds", "builds", build_id)
    except HTTPError as error:
        if error.code not in {403, 409, 422}:
            raise
        groups = group_ids(client, build_id, group_id)
        if groups == {group_id}:
            return
        if groups:
            raise ValueError("Apple reported an unexpected testing group") from error
        add_relationship(client, f"builds/{build_id}/relationships/betaGroups", "betaGroups", group_id)


def upload():
    metadata = json.loads((ROOT / "build.json").read_text())
    if metadata != {"version": version(), "build": BUILD, "signed": True}:
        raise ValueError("Unexpected signed internal archive metadata")
    with AppleClient() as client:
        audience = solo_audience(client)
        group_id, _, automatic = audience
        if client.find_build(metadata["version"], BUILD) is not None:
            raise ValueError(f"TestFlight build number {BUILD} is already in use")
        export_ios(ROOT, internal_only=True)
        build = client.processed_build(metadata["version"], BUILD)
        if build["attributes"]["buildAudienceType"] != "INTERNAL_ONLY":
            raise ValueError("Apple did not mark this build Internal Only")
        build_id = build["id"]
        if solo_audience(client) != audience:
            raise ValueError("Internal tester changed while Apple was processing the build")
        print(f"Apple processed TestFlight {metadata['version']} ({BUILD}) as VALID and INTERNAL_ONLY.", flush=True)
        assignment_error = None
        if not automatic and not group_ids(client, build_id, group_id):
            try:
                attach_group(client, build_id, group_id)
            except HTTPError as error:
                if error.code not in {403, 409, 422}:
                    raise
                assignment_error = error
        for _ in range(12):
            groups = set() if automatic else group_ids(client, build_id, group_id)
            if groups and groups != {group_id}:
                raise ValueError("Apple reported an unexpected testing group")
            if automatic or groups == {group_id}:
                detail = client.get("buildBetaDetails", **{"filter[build]": build_id})["data"]
                if len(detail) == 1 and detail[0]["attributes"]["internalBuildState"] == "IN_BETA_TESTING":
                    if solo_audience(client) != audience:
                        raise ValueError("Internal tester changed after assigning the build")
                    method = "automatic distribution" if automatic else "group assignment"
                    print(f"TestFlight {metadata['version']} ({BUILD}) is VALID, INTERNAL_ONLY and available to the sole internal tester via {method}.")
                    return
            time.sleep(10)
    raise ValueError("Apple has not confirmed availability exclusively to the intended internal group") from assignment_error


def check_visibility():
    release = version()
    with AppleClient() as client:
        build = client.processed_build(release, BUILD, timeout=0)
        if build["attributes"]["buildAudienceType"] != "INTERNAL_ONLY":
            raise ValueError("Apple did not mark this build Internal Only")
        group_id, _, automatic = solo_audience(client)
        build_id = build["id"]
        details = client.get(f"builds/{build_id}/buildBetaDetail")["data"]["attributes"]
        state = details["internalBuildState"]
        print(f"TestFlight {release} ({BUILD}) is VALID and INTERNAL_ONLY. "
              f"Apple beta state {state}. Automatic distribution {automatic}.", flush=True)
        if state != "IN_BETA_TESTING" or (
            not automatic and group_ids(client, build_id, group_id) != {group_id}
        ):
            raise ValueError("Apple has not confirmed availability exclusively to the intended internal group")
        print(f"TestFlight {release} ({BUILD}) is available to the sole internal tester.")


def main():
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("GITHUB_REF") != "refs/heads/main":
        raise ValueError("Internal diagnostic distribution requires trusted main CI")
    expected_source = os.environ.get("SOURCE")
    if not expected_source or source_sha() != expected_source:
        raise ValueError("Unexpected diagnostic source revision")
    if sys.argv[1:] == ["archive"]:
        archive_ios(True, number=BUILD)
        package_ios(number=BUILD)
        app = Path("apps/gui/src-tauri/gen/apple/build/khor-gui_iOS.xcarchive/Products/Applications/Khor.app/Khor")
        with app.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as binary:
            for marker in (
                b"directory native stage", b"dial_lock_waiting", b"early_stream_opening",
                b"stream_opening", b"native_dispatch", b"relay_datagram_routed",
                b"relay_datagram_batch_started",
            ):
                if binary.find(marker) == -1:
                    raise ValueError(f"The signed iOS archive lacks {marker.decode()}")
    elif sys.argv[1:] == ["upload"]:
        upload()
    elif sys.argv[1:] == ["check-visibility"]:
        check_visibility()
    elif sys.argv[1:] == ["check-audience"]:
        with AppleClient() as client:
            _, _, automatic = solo_audience(client)
            if client.find_build(version(), BUILD) is not None:
                raise ValueError(f"TestFlight build number {BUILD} is already in use")
            print(f"Verified the existing solo internal group and unused build number {BUILD}. "
                  f"Automatic distribution: {automatic}.", flush=True)
    else:
        raise ValueError("Expected check-audience, check-visibility, archive or upload")


if __name__ == "__main__":
    main()
