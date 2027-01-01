$version: "2"

// authzdesk（権限管理のサービス）の API。使い手（Web Capture など）が、主体が区分にその関係を持つかを訊く。
// 判定のたびに OpenFGA に強い一貫で訊き、答えを覚えない（外した権限は、次の要求から効く）。
// 付け外しと画面は、この定義の外の手書きの道（crates/server/src/ui.rs）に在る。
namespace ai.authzdesk

use aws.protocols#restJson1
use smithy.framework#ValidationException
use smithy.test#httpRequestTests
use smithy.test#httpResponseTests

@restJson1
@title("authzdesk")
@httpBearerAuth
service Authzdesk {
    version: "1.0"
    operations: [
        GetHealth
        Check
        CheckBatch
    ]

    // 操作の前の守りの層（server の生成した骨の外）が返す誤り。どの操作の答えにもなり得る。
    errors: [
        Forbidden
        PayloadTooLarge
        Unavailable
    ]
}

/// 動いているかと、バージョンと、authzdesk の今の時刻。呼ぶ先（OpenFGA）には依らない。資格は要らない。
@readonly
@auth([])
@http(method: "GET", uri: "/healthz")
@httpRequestTests([
    {
        id: "GetHealthRequest"
        documentation: "本文も引数も無い"
        protocol: restJson1
        method: "GET"
        uri: "/healthz"
    }
])
@httpResponseTests([
    {
        id: "GetHealthResponse"
        documentation: "状態・バージョン・今の時刻を返す"
        protocol: restJson1
        code: 200
        headers: { "Content-Type": "application/json" }
        body: """
            {"status":"ok","version":"0.1.0","now":"2026-11-29T00:00:00Z"}"""
        bodyMediaType: "application/json"
        params: { status: "ok", version: "0.1.0", now: 1795910400 }
    }
])
operation GetHealth {
    output := {
        @required
        status: String

        @required
        version: String

        @required
        now: DateTime
    }
}

/// 主体が区分にその関係を持つかを訊く。資格（使い手の鍵）の使い手の区分だけを訊ける（よその使い手の区分は 403）。
/// よその使い手の区分かは、区分の名の頭（`<使い手>/`）と資格の使い手で決める（OpenFGA に余計に訊かない。
/// 登録の命令が「組の名の頭 = その使い手」を必ず守る。`tenant#app` の tuple は記録と一覧のために残す）。
/// 毎回 OpenFGA に強い一貫で訊く。OpenFGA が答えない・混んでいる時は 503（`code` で分ける）で、許す・許さないとは分ける。
@http(method: "POST", uri: "/api/check")
@httpRequestTests([
    {
        id: "CheckRequest"
        documentation: "主体・関係・区分を本文で送る"
        protocol: restJson1
        method: "POST"
        uri: "/api/check"
        headers: { "Content-Type": "application/json" }
        body: """
            {"subject":"user:idp/0a1b2c3d","relation":"can_edit","area":"webcapture/acme/robots-exemptions"}"""
        bodyMediaType: "application/json"
        params: { subject: "user:idp/0a1b2c3d", relation: "can_edit", area: "webcapture/acme/robots-exemptions" }
    }
])
@httpResponseTests([
    {
        id: "CheckResponse"
        documentation: "許すかを返す"
        protocol: restJson1
        code: 200
        headers: { "Content-Type": "application/json" }
        body: """
            {"allowed":false}"""
        bodyMediaType: "application/json"
        params: { allowed: false }
    }
])
operation Check {
    input := with [CheckItem] {}

    output := {
        @required
        allowed: Boolean
    }

    errors: [
        ValidationException
        Unauthorized
    ]
}

/// いくつもの問いを 1 度に訊く（50 件まで）。答えは問いと同じ順。
/// 受けるかは一括ごとに決める: 混んでいて受けられなければ、一括の全体を 503（`errors.overloaded`）で返す。
/// 受けた後の項目ごとの誤り（よその使い手の区分・OpenFGA がその項目に答えなかった）は、その項目の `error` で返し、ほかの項目は答える。
/// OpenFGA に届かない・OpenFGA の答えを待つ間に締め切りを越えた時は、一括の全体を 503（`errors.unavailable`）で返す
/// （資格を引く待ちや OpenFGA の枠の待ちで締め切りを越えた時は、混んでいる時と同じ `errors.overloaded`）。
@http(method: "POST", uri: "/api/check-batch")
@httpRequestTests([
    {
        id: "CheckBatchRequest"
        documentation: "問いの並びを本文で送る"
        protocol: restJson1
        method: "POST"
        uri: "/api/check-batch"
        headers: { "Content-Type": "application/json" }
        body: """
            {"checks":[{"subject":"user:idp/0a1b2c3d","relation":"can_view","area":"webcapture/acme/robots-exemptions"}]}"""
        bodyMediaType: "application/json"
        params: {
            checks: [
                { subject: "user:idp/0a1b2c3d", relation: "can_view", area: "webcapture/acme/robots-exemptions" }
            ]
        }
    }
])
@httpResponseTests([
    {
        id: "CheckBatchResponse"
        documentation: "項目ごとに、許すか誤りかを返す"
        protocol: restJson1
        code: 200
        headers: { "Content-Type": "application/json" }
        body: """
            {"results":[{"allowed":true},{"error":{"code":"errors.foreignArea","message":"この資格の使い手の区分でない"}}]}"""
        bodyMediaType: "application/json"
        params: {
            results: [
                { allowed: true }
                { error: { code: "errors.foreignArea", message: "この資格の使い手の区分でない" } }
            ]
        }
    }
])
operation CheckBatch {
    input := {
        @required
        checks: CheckItems
    }

    output := {
        @required
        results: CheckResults
    }

    errors: [
        ValidationException
        Unauthorized
    ]
}

/// 問い 1 つ。
@mixin
structure CheckItem {
    @required
    subject: Subject

    @required
    relation: Relation

    @required
    area: AreaName
}

structure CheckBatchItem with [CheckItem] {}

@length(min: 1, max: 50)
list CheckItems {
    member: CheckBatchItem
}

list CheckResults {
    member: CheckResult
}

/// 項目の答え: 許すか（`allowed`）か、その項目の誤り（`error`）。
union CheckResult {
    allowed: Boolean
    error: ItemError
}

/// 一括の項目の誤り。`code` は字の鍵で、今は `errors.foreignArea`（よその使い手の区分）・`errors.unavailable`（OpenFGA がその項目に答えなかった）の 2 つ。
/// 混んでいる・OpenFGA に届かない・締め切りを越えた時は、項目の誤りにせず、一括の全体を 503（`Unavailable`）で返す。
structure ItemError {
    @required
    code: String

    @required
    message: String
}

/// 主体: IdP の利用者（`user:idp/<sub>`）か、castlist のアクター（`actor:<UUID>`。柵の使い手の区分だけ）。
@length(min: 1, max: 300)
@pattern("^(user:idp/[A-Za-z0-9._@+-]{1,255}|actor:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$")
string Subject

/// 訊いてよい関係（区分の計算した関係だけ。viewer・editor などの元の関係は訊けない）。
enum Relation {
    CAN_VIEW = "can_view"
    CAN_EDIT = "can_edit"
    CAN_MANAGE = "can_manage"
}

/// 区分の名: `<使い手>/<組>/<区分>`（例 `webcapture/acme/robots-exemptions`）。
/// 上限は 251 字: OpenFGA の object は 256 字までで、頭に `area:` の 5 字が付くため（pattern の一番長い名も 63+1+123+1+63 = 251）。
/// 組の名は `.` で始めない（`.`・`..` だけの名を断る）。
@length(min: 5, max: 251)
@pattern("^[a-z0-9][a-z0-9-]{0,62}/[A-Za-z0-9-][A-Za-z0-9._-]{0,122}/[a-z0-9][a-z0-9-]{0,62}$")
string AreaName

/// 時刻（RFC 3339）。
@timestampFormat("date-time")
timestamp DateTime

/// 字の差し込む値（`{{n}}` など）。
map ErrorValues {
    key: String
    value: Long
}

/// 資格（`Authorization: Bearer <使い手の鍵>`）が無い・違う。
@error("client")
@httpError(401)
structure Unauthorized {
    @required
    message: String

    @required
    code: String

    values: ErrorValues
}

/// 受けない要求。`Host` が 127.0.0.1・localhost でない要求・よその site のページからの書く要求（守りの層）・
/// 資格の使い手のでない区分（`errors.foreignArea`）を断る。
@error("client")
@httpError(403)
structure Forbidden {
    @required
    message: String

    @required
    code: String

    values: ErrorValues
}

/// 本文が上限より大きい（守りの層）。
@error("client")
@httpError(413)
structure PayloadTooLarge {
    @required
    message: String

    @required
    code: String

    values: ErrorValues
}

/// 混んでいる（`errors.overloaded`）・OpenFGA が答えない（`errors.unavailable`）・資格の表を読めない（`errors.storeUnavailable`）・時間がかかりすぎた（守りの層）。
/// 少し待って送り直す。許さない（`allowed: false`）とは違う: 判定できなかった。
/// 判定の締め切りは受けてから 1.5 秒（既定）。使い手は、時間切れをこれより長く（例 2 秒）取り、503 の印で判定できないことを知る。
@error("server")
@httpError(503)
@retryable
structure Unavailable {
    @required
    message: String

    @required
    code: String

    values: ErrorValues
}
