# Firmar winlite para quitar el aviso de «editor desconocido»

Estado: **los ejecutables aún no están firmados**. Hace falta un certificado a nombre de una
identidad verificada; no se puede generar desde el código. Datos consultados en diciembre de 2026.

## Qué no sirve

- **Certificado autofirmado:** SmartScreen lo trata igual que sin firma en otros equipos.
- **Certificado EV (400 USD/año o más):** ya no salta SmartScreen en la primera descarga.
- Cualquier certificado nuevo empieza **sin reputación**: el aviso puede seguir unas semanas,
  pero ya muestra el nombre del editor y desaparece al acumular instalaciones limpias.

## Opciones

| Opción | Coste | Condiciones |
|---|---|---|
| [SignPath Foundation](https://signpath.org/terms) | Gratis | Proyecto de código abierto. El editor que aparece es «SignPath Foundation». |
| Certificado OV de una CA | 150–300 USD/año | Verificación de identidad; la clave va en un token o HSM. |
| [Azure Artifact Signing](https://learn.microsoft.com/azure/artifact-signing/faq) | ~10 USD/mes | Particulares solo en EE. UU. y Canadá. |
| Microsoft Store (MSIX) | Sin certificado propio | Hay que empaquetar como MSIX; una app que cambia el registro puede no pasar la revisión. |

Fuente de las comparativas: [opciones de firma de Microsoft](https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options).

## Camino recomendado: SignPath Foundation

Ya cumplido en este repositorio: licencia MIT, código público, compilación en GitHub Actions,
nombre de producto y versión dentro del `.exe`, y avisos antes de cambiar el sistema.

Pendiente (solo puede hacerlo el dueño del repositorio):

1. Activar la verificación en dos pasos en GitHub.
2. Solicitar el proyecto en <https://signpath.org/apply>. La aceptación es discrecional y piden
   cierta reputación verificable; un proyecto muy nuevo puede ser rechazado.
3. **Cuando lo acepten**, añadir al README la sección «Code signing policy» con la frase
   `Free code signing provided by SignPath.io, certificate by SignPath Foundation`, los roles del
   equipo y la política de privacidad (winlite no envía datos).
4. Añadir al workflow la acción de SignPath con el token como secreto y aprobar cada release.

## Mientras tanto (en tus propios equipos)

Clic derecho en `winlite.exe` → **Propiedades** → marcar **Desbloquear** → Aceptar.
Comprueba antes la descarga con `SHA256SUMS.txt`.
