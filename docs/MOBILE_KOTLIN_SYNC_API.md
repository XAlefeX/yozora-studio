# Yozora Mobile Sync API v1 (Kotlin / Android Companion Spec)

O Yozora Desktop (PC) já inclui uma ponte bidirecional pronta para conectar ao seu futuro app **Android em Kotlin (Jetpack Compose + Retrofit / OkHttp)** com **merge CRDT sem perda de dados** (episódios assistidos, capítulos lidos, favoritos, listas personalizadas, notas e aliases de busca).

Existem **2 modos compatíveis entre si** (ambos usam o mesmo formato portável `UserLibraryData` em JSON/GZIP):

1. **Sincronização Direta na Rede Local (Wi-Fi LAN):** servidor HTTP embutido no Yozora PC (`http://<IP_LOCAL>:47832`, configurável na aba **Listas → Conectar Nuvem → Sincronização Celular Kotlin**).
2. **Sincronização Remota em Nuvem (Internet):** o app Android pode ler/escrever o mesmo arquivo `yozora-backup.json.gz` no Google Drive (`appDataFolder`), WebDAV (Koofr/InfiniCLOUD), OneDrive ou Dropbox e aplicar a mesma lógica de merge.

---

## Endpoints HTTP (LAN Sync v1)

Base URL exibida no Yozora PC (ex: `http://192.168.1.15:47832`):

| Método | Rota | Autenticação | Função |
|---|---|---|---|
| `GET` | `/api/v1/health` | Pública | Verifica se o PC está online e a versão do protocolo (`1`) |
| `POST` | `/api/v1/pair` | PIN de 6 dígitos | Troca `{ "pin": "123456", "deviceName": "Galaxy S24" }` por um `Bearer token` persistente |
| `GET` | `/api/v1/sync/status` | `Bearer <token>` | Retorna contadores rápidos (`totalEntries`, `totalFavorites`, `totalUnitsCompleted`, `lastUpdatedAt`) |
| `GET` | `/api/v1/sync/pull` | `Bearer <token>` | Baixa o snapshot completo da biblioteca (suporta `Accept-Encoding: gzip`) |
| `POST` | `/api/v1/sync/merge` | `Bearer <token>` | Envia a biblioteca do celular (JSON ou GZIP), faz **merge bidirecional** no PC e devolve a biblioteca unificada |

> **Segurança:** o endpoint nunca exporta tokens OAuth do PC nem chaves de API para o celular.

---

## Modelos Kotlin (`kotlinx.serialization` + Retrofit)

```kotlin
import kotlinx.serialization.Serializable
import retrofit2.http.Body
import retrofit2.http.GET
import retrofit2.http.Header
import retrofit2.http.POST

@Serializable
data class PairRequest(
    val pin: String,
    val deviceName: String
)

@Serializable
data class PairResponse(
    val token: String,
    val protocolVersion: Int,
    val syncFormat: String
)

@Serializable
data class LibraryEntryDto(
    val entryKey: String,
    val mediaKind: String, // "anime" | "movie" | "series" | "manga"
    val title: String,
    val titleAlt: String? = null,
    val aliases: List<String> = emptyList(),
    val coverUrl: String = "",
    val isFavorite: Boolean = false,
    val watchStatus: String = "watching", // "watching" | "completed" | "plan_to" | "on_hold" | "dropped"
    val listIds: List<String> = emptyList(),
    val userRating: Int? = null,
    val notes: String? = null,
    val completedUnits: List<String> = emptyList(), // ex: ["1", "2", "375.5"]
    val totalUnits: Int? = null,
    val lastUnitNumber: Float? = null,
    val lastUnitLabel: String? = null,
    val updatedAt: String
)

@Serializable
data class CustomListDto(
    val id: String,
    val name: String,
    val icon: String,
    val color: String,
    val system: Boolean,
    val createdAt: String
)

@Serializable
data class UserLibraryDataDto(
    val schemaVersion: Int = 1,
    val updatedAt: String,
    val customLists: List<CustomListDto> = emptyList(),
    val entries: Map<String, LibraryEntryDto> = emptyMap()
)

@Serializable
data class MergeResponseDto(
    val merged: Boolean,
    val added: Int,
    val updated: Int,
    val library: UserLibraryDataDto
)

interface YozoraSyncApi {
    @GET("/api/v1/health")
    suspend fun health(): Map<String, String>

    @POST("/api/v1/pair")
    suspend fun pair(@Body req: PairRequest): PairResponse

    @GET("/api/v1/sync/pull")
    suspend fun pullLibrary(
        @Header("Authorization") bearer: String,
        @Header("X-Yozora-Device") device: String = "Yozora Android"
    ): UserLibraryDataDto

    @POST("/api/v1/sync/merge")
    suspend fun mergeLibrary(
        @Header("Authorization") bearer: String,
        @Header("X-Yozora-Device") device: String = "Yozora Android",
        @Body localLibrary: UserLibraryDataDto
    ): MergeResponseDto
}
```

## Fluxo recomendado no Android (WorkManager + Abertura do App)

1. Escaneie o JSON de pareamento exibido no Yozora PC (ou digite IP + PIN de 6 dígitos) e chame `POST /api/v1/pair` uma única vez para salvar o `token` no `EncryptedSharedPreferences`.
2. Sempre que o usuário marcar um capítulo lido / episódio assistido (ou abrir o app no Wi-Fi), envie `POST /api/v1/sync/merge` com a biblioteca local e substitua o banco local pelo campo `response.library` retornado.
3. Fora de casa (4G/5G), use o mesmo `UserLibraryDataDto` serializado em `yozora-backup.json.gz` no Google Drive / WebDAV para manter PC e celular sempre em dia.
