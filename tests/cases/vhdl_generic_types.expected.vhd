entity e is
  generic (
    W : natural := 8;
    type T;
    type U is private;
    function f (a : T) return boolean is <>;
    impure function g return T;
    procedure p (x : in T) is default_p;
    package q is new work.gp generic map (<>)
  );
end;
