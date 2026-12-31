package ar.com.fichio.care

import android.app.Activity
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.print.PrintAttributes
import android.print.PrintManager
import android.webkit.WebView
import android.webkit.WebViewClient
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class PrintOptions {
  lateinit var html: String
  var jobName: String? = null
}

@TauriPlugin
class PrintPlugin(private val activity: Activity) : Plugin(activity) {
  private var printWebView: WebView? = null

  @Command
  fun printHtml(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(PrintOptions::class.java)
      val jobName = args.jobName?.takeIf { it.isNotBlank() } ?: "Solicitud de estudio"
      Handler(Looper.getMainLooper()).post {
        try {
          val webView = WebView(activity)
          printWebView = webView
          webView.webViewClient = object : WebViewClient() {
            override fun onPageFinished(view: WebView?, url: String?) {
              try {
                val printManager =
                  activity.getSystemService(Context.PRINT_SERVICE) as PrintManager
                val adapter = webView.createPrintDocumentAdapter(jobName)
                val attrs = PrintAttributes.Builder()
                  .setMediaSize(PrintAttributes.MediaSize.ISO_A4)
                  .build()
                printManager.print(jobName, adapter, attrs)
                invoke.resolve()
              } catch (e: Exception) {
                invoke.reject(e.message ?: "No se pudo iniciar la impresión")
              }
            }
          }
          webView.loadDataWithBaseURL(null, args.html, "text/html", "utf-8", null)
        } catch (e: Exception) {
          invoke.reject(e.message ?: "No se pudo preparar la impresión")
        }
      }
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "No se pudo preparar la impresión")
    }
  }
}
