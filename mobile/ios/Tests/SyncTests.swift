import XCTest
@testable import SuiLeaf

final class SyncTests: XCTestCase {
    private var profile: S3Profile {
        S3Profile([
            "endpoint": "https://s3.example.invalid:9443",
            "bucket": "private-notes",
            "prefix": "vault/mobile",
            "region": "regional-1",
            "pathStyle": true,
            "autoSync": true,
            "accessKey": "discard-test-value",
            "secretKey": "discard-test-value"
        ])
    }

    func testAutomaticSwitchDoesNotExposeCredentials() {
        var draft = profile
        draft.automatic = false
        XCTAssertNil(draft.problem(original: profile))
        XCTAssertNil(draft.payload["accessKey"])
        XCTAssertNil(draft.payload["secretKey"])
        XCTAssertEqual(draft.payload["autoSync"] as? Bool, false)
    }

    func testCredentialPairAndTargetMustMatch() {
        var draft = profile
        XCTAssertNotNil(draft.problem(original: nil))
        draft.prefix = "other"
        XCTAssertNotNil(draft.problem(original: profile))
        draft.accessKey = "example"
        XCTAssertNotNil(draft.problem(original: profile))
        draft.secretKey = "example"
        XCTAssertNil(draft.problem(original: nil))
        for prefix in ["", "other/", "../vault", "/root", "a//b", "b/.", "b/c?q"] {
            draft.prefix = prefix
            XCTAssertNotNil(draft.problem(original: nil))
        }
        draft.prefix = "other"
        for endpoint in ["http://a.invalid", "https://x@y.invalid", "https://y.invalid/z",
                         "https://y.invalid?name", "https://y.invalid#tag"] {
            draft.endpoint = endpoint
            XCTAssertNotNil(draft.problem(original: nil))
        }
    }

    func testPollingRespectsDeviceAndSession() {
        var next = SyncSchedule(epoch: 1, active: false, configured: true, automatic: true,
                                online: true, busy: false, mutation: 1)
        XCTAssertNil(next.operation)
        next.active = true
        XCTAssertEqual(next.operation, "tick")
        next.online = false
        XCTAssertNil(next.operation)
        next.busy = true
        next.automatic = false
        XCTAssertEqual(next.operation, "status")
        next.active = false
        XCTAssertNil(next.operation)
        next.active = true
        next.configured = false
        XCTAssertNil(next.operation)
    }

    func testConflictTokenIsSeparateFromRevisionAndPassword() throws {
        let conflict = ConflictBatch([
            "id": "synthetic", "kind": "note", "rev": "state", "locked": false,
            "choices": [["rev": "a", "locked": false], ["rev": "b", "locked": true]]
        ])
        XCTAssertTrue(conflict.needsPassword)
        let choice = try XCTUnwrap(conflict.choices.first)
        let preview = conflict.request("getRevision", choice: choice, password: "example")
        XCTAssertEqual(preview.string("rev"), "a")
        XCTAssertNil(preview["chosenRev"])
        let resolve = conflict.request("resolve", choice: choice, password: "example")
        XCTAssertEqual(resolve.string("rev"), "state")
        XCTAssertEqual(resolve.string("chosenRev"), "a")
        XCTAssertEqual(resolve.string("password"), "example")
    }

    func testDifferentPasswordsAreScopedToLockedRevisions() throws {
        let batch = ConflictBatch([
            "id": "note", "kind": "note", "rev": "heads",
            "choices": [["rev": "a", "locked": true], ["rev": "b", "locked": true],
                        ["rev": "public", "locked": false]]
        ])
        let choice = try XCTUnwrap(batch.choices.first)
        let old = ["a": "first", "b": "second", "stale": "ignore", "public": "ignore"]
        for operation in ["getRevision", "resolve"] {
            let request = batch.request(operation, choice: choice, password: "final", passwords: old)
            XCTAssertEqual(request["passwords"] as? [String: String], ["a": "first", "b": "second"])
            XCTAssertEqual(request.string("password"), "final")
            XCTAssertEqual(request.string("rev"), operation == "resolve" ? "heads" : "a")
        }
        let defaults = batch.request("resolve", choice: choice, password: "final", passwords: ["a": ""])
        XCTAssertNil(defaults["passwords"])
        XCTAssertNil(batch.request("getRevision", choice: choice, password: "same")["passwords"])
    }
}
