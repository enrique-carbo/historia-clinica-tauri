import { KeyRound, Sprout, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatError, isErrorCode } from "../utils/errors";
import { Button } from "./ui/Button";
import { Alert } from "./ui/Alert";
import { Input } from "./ui/Input";
import { useAuthStore } from "../stores/useAuthStore";
import { AppVersion } from "./ui/AppVersion";

export function AuthBox() {
  const [bootstrap, setBootstrap] = useState<boolean | null>(null);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [needsSeed, setNeedsSeed] = useState(false);
  const [seedPhrase, setSeedPhrase] = useState("");

  // Break-glass: recuperar el acceso con la frase semilla (resetea la
  // contraseña del administrador, queda en audit_log)
  const [recovering, setRecovering] = useState(false);
  const [recoverSeed, setRecoverSeed] = useState("");
  const [recoverPassword, setRecoverPassword] = useState("");

  // <-- Extraemos la función que actualiza el estado global
  const unlockVault = useAuthStore((state) => state.unlockVault);

  // ¿La instalación no tiene usuarios? → modo bootstrap (crear el primer
  // administrador). Si ya hay usuarios, el registro está cerrado.
  useEffect(() => {
    invoke<number>("count_users")
      .then((count) => setBootstrap(count === 0))
      .catch(() => setBootstrap(false));
  }, []);

  const doLogin = async (seed?: string) => {
    const user = await invoke<{
      user_id: string;
      username: string;
      role: string;
    }>("login_user", {
      form: { username, password_plain: password },
    });

    // El backend deriva el user_id de la sesión de `login_user`; no se manda
    // desde el frontend (evita abrir la bóveda de otra cuenta).
    await invoke("unlock_vault", {
      password: password,
      seedPhrase: seed ?? null,
    });

    // INYECTAMOS DIRECTAMENTE EN EL ESTADO GLOBAL:
    unlockVault(user);

    // Limpiamos las referencias a la contraseña y la frase en JS. Ojo: en V8
    // esto solo libera referencias — no es un borrado criptográfico (ver
    // README, "Límites de zeroize").
    setPassword("");
    setSeedPhrase("");
  };

  const handleSubmit = async (e: React.SubmitEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);

    try {
      if (bootstrap) {
        // Bootstrap: crea el primer usuario como administrador (el backend
        // fuerza el rol y rechaza si ya existe algún usuario).
        await invoke<string>("register_user", {
          form: { username, password_plain: password },
        });
        // Pasamos al login con las credenciales recién creadas
        await doLogin();
      } else {
        try {
          await doLogin();
        } catch (err) {
          if (isErrorCode(err, "SEED_REQUIRED")) {
            setNeedsSeed(true);
            setError(null);
            return;
          }
          throw err;
        }
      }
    } catch (err) {
      setError(formatError(err));
    } finally {
      setLoading(false);
    }
  };

  const handleSeedSubmit = async (e: React.SubmitEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);

    try {
      await doLogin(seedPhrase.trim());
      setNeedsSeed(false);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setLoading(false);
    }
  };

  const handleRecoverSubmit = async (e: React.SubmitEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);
    try {
      const user = await invoke<{
        user_id: string;
        username: string;
        role: string;
      }>("seed_recovery", {
        seedPhrase: recoverSeed.trim(),
        newPassword: recoverPassword,
      });
      unlockVault(user);
      // Referencias limpiadas (no garantía de borrado en V8 — ver README).
      setRecoverSeed("");
      setRecoverPassword("");
    } catch (err) {
      setError(formatError(err));
    } finally {
      setLoading(false);
    }
  };

  const backToLogin = () => {
    setRecovering(false);
    setRecoverSeed("");
    setRecoverPassword("");
    setError(null);
  };

  if (bootstrap === null) {
    return (
      <div className="w-[calc(100%-2rem)] max-w-md mx-auto mt-8 sm:mt-24 bg-surface p-5 sm:p-8 rounded-lg border border-border text-center text-text-muted text-sm">
        Verificando instalación…
      </div>
    );
  }

  return (
    <div className="w-[calc(100%-2rem)] max-w-md mx-auto mt-8 mb-8 sm:mt-24 bg-surface p-5 sm:p-8 rounded-lg border border-border shadow-2xl">
      <h2 className="flex items-center gap-2 text-xl font-bold text-text-primary mb-1">
        {bootstrap ? (
          <>
            <Sprout size={22} aria-hidden="true" /> Crear Primer Administrador
          </>
        ) : recovering ? (
          <>
            <TriangleAlert size={22} aria-hidden="true" /> Recuperar Acceso
          </>
        ) : (
          <>
            <KeyRound size={22} aria-hidden="true" /> Iniciar Sesión Core
          </>
        )}
      </h2>
      <p className="text-xs text-text-muted mb-6">
        {bootstrap
          ? "Esta instalación no tiene usuarios. Creá la cuenta administradora (será la dueña de la gestión técnica)."
          : recovering
            ? "Recuperación de emergencia: restablecé la contraseña del administrador con la frase semilla."
            : "Acceso local encriptado mediante Argon2id"}
      </p>

      {error && <Alert variant="error" className="my-3">{error}</Alert>}

      {/* Recuperación break-glass con frase semilla */}
      {!bootstrap && recovering ? (
        <form onSubmit={handleRecoverSubmit} className="flex flex-col gap-4">
          <div className="p-3 bg-purple-900/80 border border-purple-950 rounded-lg">
            <p className="text-xs text-purple-200">
              <TriangleAlert size={16} className="inline-block align-text-bottom shrink-0" aria-hidden="true" /> Esto <strong>restablece la contraseña del administrador</strong> y entra
              directamente al sistema. Requiere la <strong>frase semilla</strong> (6 palabras del
              papel) y queda registrado en la auditoría. Si solo olvidaste tu contraseña personal,
              pedile al administrador que te la resetee.
            </p>
          </div>
          <div>
            <Input
              type="text"
              label="Frase Semilla"
              value={recoverSeed}
              onChange={(e) => setRecoverSeed(e.target.value)}
              required
              placeholder="palabra1 palabra2 ... palabra6"
            />
          </div>
          <div>
            <Input
              type="password"
              label="Nueva contraseña del administrador (mínimo 8)"
              value={recoverPassword}
              onChange={(e) => setRecoverPassword(e.target.value)}
              required
              placeholder="••••••••"
              minLength={8}
            />
          </div>
          <Button type="submit" isLoading={loading} className="w-full">
            Restablecer y entrar
          </Button>
          <Button
            variant="ghost"
            onClick={backToLogin}
            className="w-full underline text-center"
          >
            Volver
          </Button>
        </form>
      ) : !bootstrap && needsSeed ? (
        <form onSubmit={handleSeedSubmit} className="flex flex-col gap-4">
          <div className="p-3 bg-yellow-900/80 border border-yellow-950 rounded-lg">
            <p className="text-xs text-yellow-200">
              <Sprout size={16} className="inline-block align-text-bottom shrink-0" aria-hidden="true" /> Este usuario necesita la <strong>frase semilla</strong> (6 palabras del papel) para
              acceder a los datos cifrados de esta instalación.
            </p>
          </div>
          <div>
            <Input
              type="text"
              label="Frase Semilla"
              value={seedPhrase}
              onChange={(e) => setSeedPhrase(e.target.value)}
              required
              placeholder="palabra1 palabra2 ... palabra6"
            />
          </div>
          <Button type="submit" isLoading={loading} className="w-full">
            Desbloquear con Seed
          </Button>
          <Button
            variant="ghost"
            onClick={() => {
              setNeedsSeed(false);
              setSeedPhrase("");
              setError(null);
            }}
            className="w-full underline text-center"
          >
            Volver
          </Button>
        </form>
      ) : (
        <form onSubmit={handleSubmit} className="flex flex-col gap-4">
        {/* Input Usuario */}
        <div>
          <Input
            type="text"
            label="Usuario"
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            required
            placeholder={bootstrap ? "ej: admin_principal" : "ej: enrique_dev"}
          />
        </div>

        {/* Input Contraseña */}
        <div>
          <Input
            type="password"
            label={bootstrap ? "Contraseña (mínimo 8)" : "Contraseña"}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            required
            placeholder="••••••••"
            minLength={8}
          />
        </div>

        {bootstrap && (
          <div className="p-3 bg-blue-900/80 border border-blue-950 rounded-lg">
            <p className="text-xs text-blue-200">
              Esta cuenta quedará con rol <strong>Administrador</strong>: podrá dar de
              alta al resto de los usuarios, resetear contraseñas y rotar la frase
              semilla. Después de crearla no habrá más registro libre.
            </p>
          </div>
        )}

        {/* Botón Principal */}
        <Button type="submit" isLoading={loading} className="w-full mt-2">
          {bootstrap ? "Crear Administrador" : "Ingresar al Sistema"}
        </Button>

        {!bootstrap && (
          <button
            type="button"
            onClick={() => {
              setRecovering(true);
              setNeedsSeed(false);
              setError(null);
            }}
            className="text-xs text-text-muted hover:text-text-primary underline text-center mt-1"
          >
            ¿Olvidaste la contraseña? → Recuperar con frase semilla
          </button>
        )}
      </form>
      )}

      <AppVersion className="mt-6 block w-full text-center" />
    </div>
  );
}
