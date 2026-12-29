package app.suileaf

import org.json.JSONArray
import org.json.JSONObject

/** Rust JNI entry points. The API never stores a request/response transcript. */
internal object NativeBridge {
    init { System.loadLibrary("suileaf_bridge") }
    external fun open(dir: String): String
    external fun call(request: String): String
}

internal class CoreFailure(message: String) : Exception(message)

internal fun decodeReply(raw: String): JSONObject {
    val response = JSONObject(raw)
    if (!response.optBoolean("ok")) {
        throw CoreFailure(response.str("error", "操作失败，请稍后重试"))
    }
    return when (val data = response.opt("data")) {
        is JSONObject -> data
        is JSONArray -> json("items" to data)
        else -> json("value" to data)
    }
}
