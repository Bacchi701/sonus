# Diseño

Fecha: 26 de diciembre de 2026.

## Qué es y para qué

Una app de escritorio para Windows, de uso personal, que reemplaza a la app oficial de Spotify en el
día a día: biblioteca, buscador, controles y música en segundo plano desde la bandeja. Lo que la
distingue es que casi no gasta memoria.

Nombre: **Chincol**, por el pájaro chileno. Es pequeño, pesa unos 20 gramos y canta todo el día.

## Metas

| Situación | Máximo en total | De eso, la app |
|---|---|---|
| Ventana abierta, con música | 75 MB | 15 MB |
| En la bandeja, con música | 66 MB | 6 MB |
| En pausa más de 10 minutos | 6 MB | 6 MB |

"RAM" es la columna Memoria del Administrador de tareas (conjunto de trabajo privado), sumando todos
los procesos: la app, el motor y cualquier proceso que el motor abra. También se informa el conjunto
de trabajo total, que cuenta además las bibliotecas de Windows compartidas con otros programas.

## Caminos evaluados

| Camino | Qué cuesta | Decisión |
|---|---|---|
| Web Playback SDK dentro de WebView2 | Necesita un navegador completo: varios cientos de MB | Descartado, no cabe en la meta |
| librespot u otro cliente hecho con ingeniería inversa | Ligero, pero va contra las condiciones de Spotify y arriesga la cuenta | Descartado, no es seguro |
| **Soloist**, el reproductor oficial sin ventana | Hay que emparejarlo una vez y cada versión caduca a los 90 días | **Elegido** |

La app se escribe en **Rust con Win32 y GDI directos**. No hay navegador, ni motor de interfaz, ni
aceleración por GPU, porque cada uno de ellos cuesta más memoria que el presupuesto entero.

## Partes

```
 Chincol.exe                                        soloist.exe (de Spotify)
┌──────────────────────────────────────┐           ┌──────────────────────┐
│ hilo principal: ventana, bandeja,    │ WebSocket │ descarga, descifra y │
│ teclas multimedia, estado            │◄─────────►│ reproduce el audio   │
│ hilo del motor: lanza y vigila ──────┼──proceso─►│                      │
│ hilo de red: Web API y carátulas     │           └──────────────────────┘
└───────────────┬──────────────────────┘
                │ HTTPS (WinHTTP)
          api.spotify.com, accounts.spotify.com, imágenes
```

- `src/nucleo`: lógica pura, sin Windows. JSON, WebSocket, protocolo de Soloist, estado de la
  reproducción, modelos de la Web API, dibujo por software y armado de cada pantalla. Se prueba en
  cualquier sistema.
- `src/plataforma`: todo lo que toca Windows. HTTP, cifrado, inicio de sesión, motor, ventana,
  bandeja y medición de memoria.

Las órdenes de cada día (pausar, saltar, volumen, posición) van directas a Soloist por WebSocket. La
Web API solo se usa para lo que Soloist no sabe hacer: leer la biblioteca, buscar y empezar una lista
en una canción concreta.

## Cómo se gasta tan poco

1. **Sin navegador.** La ventana se dibuja por franjas de 64 píxeles sobre un búfer que se reutiliza.
   Ocupa lo mismo a 900 píxeles de ancho que en una pantalla 4K.
2. **La bandeja destruye la ventana.** Al cerrar no se esconde: se liberan listas, carátulas,
   tipografías y la conexión HTTPS. Queda un icono y un hilo esperando.
3. **Las listas se cargan por páginas** y las que quedan lejos se sueltan. Una lista de 10.000
   canciones ocupa lo mismo que una de 500.
4. **A los 10 minutos en pausa se cierra el motor.** Se guarda lista, canción, segundo, volumen,
   orden aleatorio y repetición. Al volver a dar a reproducir se retoma en el mismo punto.
5. **El motor corre dentro de un objeto de trabajo de Windows** que lo cierra si la app muere y le
   devuelve al sistema la memoria que usó solo para arrancar.

## Seguridad

- El permiso de Spotify se pide con PKCE en el navegador. La app nunca ve la contraseña.
- El permiso de larga duración se guarda cifrado con DPAPI, ligado a la cuenta de Windows. El de corta
  duración vive solo en memoria.
- La clave de Soloist se le entrega por la entrada estándar, nunca en la línea de órdenes.
- Soloist se descarga de los servidores de Spotify y solo se ejecuta si la firma digital es válida y
  es de Spotify AB.
- Solo se habla con dominios de Spotify, siempre por HTTPS y sin seguir redirecciones.
- Sin telemetría, sin permisos de administrador y con una sola dependencia externa en tiempo de
  ejecución además de las definiciones de Windows (el lector de JPEG).

## Reglas de Spotify que marcan el diseño

- Uso personal, sin publicar la app ni redistribuir Soloist.
- No puede parecerse a Spotify en nombre, colores ni forma.
- Siempre que suena algo se ven carátula, datos, el logo de Spotify y un enlace para abrirlo allí.
- Las carátulas no se recortan ni se tapan.
- Se puede desconectar la cuenta y eso borra todos los datos.

## Aspecto

La app se piensa como el frente de una radio. El elemento propio es **el dial**: la barra de avance es
una escala con una marca cada diez segundos, un número por minuto y una aguja. No es adorno, porque
permite ver dónde cae cada minuto y soltar la aguja ahí.

| Color | Valor | Uso |
|---|---|---|
| Cordillera | `#1D2F5E` | Franja del dial |
| Trigo | `#F2C879` | Números y marcas encendidas |
| Copihue | `#E0315C` | Aguja y lo que está sonando |
| Neblina | `#E6EAF1` | Fondo claro |
| Tinta | `#17213A` | Texto |

Bahnschrift (la DIN que trae Windows, la letra de los instrumentos) para el dial, los tiempos y los
títulos. Segoe UI para las listas.

## Fuera de alcance

Letras, podcasts como sección propia, edición de playlists, ecualizador y reproducción sin conexión.
